//! The ONNX engines for Swift: Parakeet speech-to-text, "who spoke" (diarization) and voice
//! prints.
//!
//! Owned by the "engines-onnx" workstream. Thin wrappers over `skjald_core::engines`.
//!
//! * Parakeet is one engine for both seams: [`SkjaldCore::engines_use_parakeet`] loads the model
//!   and registers it as the live transcriber (`recording_set_transcription_engine`) and as the
//!   importer's engine (`importing::set_engine`). [`SkjaldCore::engines_apply_saved_choice`] does
//!   that when the person's saved choice (`transcript_settings`) is Parakeet and leaves everything
//!   alone otherwise, so the Whisper engine's registration is not disturbed.
//! * Diarization runs by itself after a take is saved and after an audio import is saved (the core
//!   starts it, see `skjald_core::engines::after_session_saved`); [`SkjaldCore::engines_diarize`]
//!   runs it again on demand. Events: `diarization-progress`, `diarization-complete`,
//!   `diarization-error` (same names and payloads as the Tauri app).
//! * Renaming a speaker enrols the voice ([`SkjaldCore::engines_spawn_enroll`], called by
//!   `rename_speaker`), so the name is remembered across meetings.

use crate::recording::{TranscribedLineRecord, TranscriptionEngine};
use crate::{SkjaldCore, SkjaldError};
use skjald_core::host::Host;
use std::sync::{Arc, Mutex};

/// What this build of the core carries.
#[derive(Debug, Clone, uniffi::Record)]
pub struct EnginesCapabilities {
    /// Parakeet speech-to-text is compiled in.
    pub parakeet: bool,
    /// Speaker diarization and voice prints are compiled in.
    pub diarization: bool,
}

/// Where the engines stand on this device.
#[derive(Debug, Clone, uniffi::Record)]
pub struct EnginesStatus {
    pub capabilities: EnginesCapabilities,
    /// The Parakeet model that is loaded and registered, if any.
    pub parakeet_loaded: Option<String>,
    /// Both diarization models are on the device (they download on first use).
    pub diarization_models_ready: bool,
}

#[cfg(feature = "parakeet")]
mod parakeet_support {
    use super::*;
    use skjald_core::engines::parakeet::ParakeetEngine;
    use skjald_core::recording::Transcriber;

    /// The loaded model, kept so a second call for the same model does not reload 670 MB.
    pub static LOADED: Mutex<Option<Arc<ParakeetEngine>>> = Mutex::new(None);

    /// The live seam: the recording engine calls this on its transcription thread, one utterance
    /// at a time.
    pub struct ParakeetLive(pub Arc<ParakeetEngine>);

    impl TranscriptionEngine for ParakeetLive {
        fn transcribe(&self, samples: Vec<f32>, language: Option<String>) -> Result<Vec<TranscribedLineRecord>, SkjaldError> {
            Transcriber::transcribe(self.0.as_ref(), &samples, language.as_deref())
                .map(|lines| {
                    lines
                        .into_iter()
                        .map(|l| TranscribedLineRecord {
                            text: l.text,
                            confidence: l.confidence,
                            uncertain_word: l.uncertain_word,
                            uncertain_start: l.uncertain_start,
                            uncertain_end: l.uncertain_end,
                            language: l.language,
                        })
                        .collect()
                })
                .map_err(SkjaldError::from_display)
        }
    }
}

#[uniffi::export]
impl SkjaldCore {
    /// Which engines this build carries (a build without the ONNX libraries says false).
    pub fn engines_capabilities(&self) -> EnginesCapabilities {
        EnginesCapabilities { parakeet: cfg!(feature = "parakeet"), diarization: cfg!(feature = "diarization") }
    }

    pub fn engines_status(&self) -> EnginesStatus {
        #[cfg(feature = "parakeet")]
        let parakeet_loaded = parakeet_support::LOADED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|e| e.model_name().to_string());
        #[cfg(not(feature = "parakeet"))]
        let parakeet_loaded = None;
        #[cfg(feature = "diarization")]
        let diarization_models_ready = skjald_core::engines::diarization::diarization_models_present(self.host.as_ref()).is_some();
        #[cfg(not(feature = "diarization"))]
        let diarization_models_ready = false;
        EnginesStatus { capabilities: self.engines_capabilities(), parakeet_loaded, diarization_models_ready }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Loads the Parakeet model `model_name` (downloaded by `download_speech_model`) and registers
    /// it for live transcription and for import. Takes a few seconds the first time. Replaces
    /// whatever engine was registered for either.
    #[allow(unused_variables)]
    pub async fn engines_use_parakeet(&self, model_name: String) -> Result<(), SkjaldError> {
        #[cfg(not(feature = "parakeet"))]
        {
            return Err(SkjaldError::Failed { message: "Parakeet is not part of this build".to_string() });
        }
        #[cfg(feature = "parakeet")]
        {
            use skjald_core::engines::parakeet::ParakeetEngine;
            let engine = {
                let loaded = parakeet_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
                match loaded {
                    Some(e) if e.model_name() == model_name => e,
                    _ => {
                        let models_dir = skjald_core::onboarding::speech::models_dir(self.host.as_ref());
                        let name = model_name.clone();
                        let e = tokio::task::spawn_blocking(move || ParakeetEngine::load(&models_dir, &name))
                            .await
                            .map_err(SkjaldError::from_display)?
                            .map_err(SkjaldError::from_display)?;
                        *parakeet_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
                        e
                    }
                }
            };
            self.recording_set_transcription_engine(Some(Arc::new(parakeet_support::ParakeetLive(engine.clone()))));
            skjald_core::importing::set_engine(Some(engine));
            Ok(())
        }
    }

    /// Reads the saved speech-to-text choice and, when it is Parakeet and the model is on the
    /// device, loads and registers it (`engines_use_parakeet`). Returns the saved provider
    /// (`"parakeet"`, `"localWhisper"`) or none when nothing was saved; for anything but Parakeet
    /// it changes nothing, so the Whisper registration stays as it is. A saved Parakeet whose
    /// model is not downloaded is an error the caller can show.
    pub async fn engines_apply_saved_choice(&self) -> Result<Option<String>, SkjaldError> {
        let Some((provider, model)) = skjald_core::engines::saved_transcript_choice(&self.pool).await else {
            return Ok(None);
        };
        if provider == skjald_core::onboarding::speech::PROVIDER_PARAKEET {
            self.engines_use_parakeet(model).await?;
        }
        Ok(Some(provider))
    }

    /// Runs "who spoke" for a session now (it also runs by itself after Stop and after an import).
    /// Downloads the two small models the first time. Returns the number of voices found; 0 when
    /// the session has no timed transcript lines. Throws when it fails; the session's
    /// `diarization_status` then says `failed` (or `unavailable` when the models could not be
    /// fetched).
    pub async fn engines_diarize(&self, meeting_id: String) -> Result<u64, SkjaldError> {
        skjald_core::engines::diarization::run_diarization(self.host.as_ref(), &self.pool, &meeting_id)
            .await
            .map(|n| n as u64)
            .map_err(SkjaldError::from_display)
    }

    /// Downloads the diarization models ahead of the first take (a few tens of MB). Idempotent.
    #[allow(unused_variables)]
    pub async fn engines_prefetch_diarization_models(&self) -> Result<(), SkjaldError> {
        #[cfg(feature = "diarization")]
        {
            skjald_core::engines::diarization::ensure_diarization_models(self.host.as_ref(), "__prefetch__")
                .await
                .map(|_| ())
                .map_err(SkjaldError::from_display)
        }
        #[cfg(not(feature = "diarization"))]
        {
            Err(SkjaldError::Failed { message: "Speaker recognition is not part of this build".to_string() })
        }
    }

    /// Stores a voice print for `speaker_id` from this session's lines, so the voice is recognised
    /// by name in later meetings. Skips quietly when "Remember voices" is off, when there is under
    /// 1.5 s of that voice, or for the owner's own "Me". `rename_speaker` already calls this.
    #[allow(unused_variables)]
    pub async fn engines_enroll_speaker(&self, meeting_id: String, speaker_id: String) -> Result<(), SkjaldError> {
        #[cfg(feature = "diarization")]
        {
            skjald_core::engines::voiceprint::enroll_speaker(self.host.as_ref(), &self.pool, &meeting_id, &speaker_id)
                .await
                .map_err(SkjaldError::from_display)
        }
        #[cfg(not(feature = "diarization"))]
        {
            Ok(())
        }
    }
}

impl SkjaldCore {
    /// Same, for a voice named everywhere (`name_voice`): there is no one session to point at, so
    /// the voice is enrolled from its most recent sessions.
    #[allow(unused_variables)]
    pub(crate) fn engines_spawn_enroll_voice(&self, speaker_id: &str) {
        #[cfg(feature = "diarization")]
        {
            let (host, pool) = (self.host.clone(), self.pool.clone());
            let speaker_id = speaker_id.to_string();
            tokio::spawn(async move {
                if let Err(e) = skjald_core::engines::voiceprint::enroll_voice_everywhere(host.as_ref() as &dyn Host, &pool, &speaker_id).await {
                    log::warn!("Voice enrolment for speaker {speaker_id} failed: {e}");
                }
            });
        }
    }

    /// Enrols a voice in the background after a rename (the rename itself must not wait for audio
    /// to be decoded). Failures are logged, never shown: the name is already saved.
    #[allow(unused_variables)]
    pub(crate) fn engines_spawn_enroll(&self, meeting_id: &str, speaker_id: &str) {
        #[cfg(feature = "diarization")]
        {
            let (host, pool) = (self.host.clone(), self.pool.clone());
            let (meeting_id, speaker_id) = (meeting_id.to_string(), speaker_id.to_string());
            tokio::spawn(async move {
                if let Err(e) = skjald_core::engines::voiceprint::enroll_speaker(host.as_ref() as &dyn Host, &pool, &meeting_id, &speaker_id).await {
                    log::warn!("Voice enrolment for speaker {speaker_id} failed: {e}");
                }
            });
        }
    }
}
