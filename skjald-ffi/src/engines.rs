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
//! * hviske (Danish) is the same shape: [`SkjaldCore::engines_use_hviske`]. Its weights are licence-gated
//!   (CC BY-NC 4.0) and are never bundled or on a public mirror; a design partner downloads them from the Skjald
//!   Cloud service ([`SkjaldCore::engines_hviske_download`]): [`SkjaldCore::engines_hviske_status`] says whether
//!   they are on the device. [`SkjaldCore::engines_choose`] applies and saves a choice of any engine.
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
    /// Danish speech-to-text (hviske) is compiled in. Its weights are separate and licence-gated.
    pub hviske: bool,
}

/// The speech-to-text engine the person chose.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeechChoice {
    /// "localWhisper", "parakeet" or "hviske".
    pub provider: String,
    pub model: String,
}

/// Whether the hviske model is on this device. It is only ever downloaded for a design partner, from the
/// Skjald Cloud service (`engines_hviske_download`); it is never on a public mirror or bundled.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HviskeStatus {
    /// The model's name: the folder under `<models>/hviske/` and what `engines_choose` takes.
    pub model: String,
    pub installed: bool,
    /// The required files that are not there yet.
    pub missing: Vec<String>,
}

/// How a hviske download ended. `code` is "done", "sign_in" (not signed in to Skjald Cloud), "not_allowed"
/// (signed in but not a design partner; `message` is the service's own sentence), "not_offered", "cancelled"
/// or "failed". `message` is for the person.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HviskeDownloadResult {
    pub code: String,
    pub message: String,
}

/// Where the engines stand on this device.
#[derive(Debug, Clone, uniffi::Record)]
pub struct EnginesStatus {
    pub capabilities: EnginesCapabilities,
    /// The Parakeet model that is loaded and registered, if any.
    pub parakeet_loaded: Option<String>,
    /// The hviske model that is loaded and registered, if any.
    pub hviske_loaded: Option<String>,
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

#[cfg(feature = "hviske")]
mod hviske_support {
    use super::*;
    use skjald_core::engines::hviske::HviskeEngine;
    use skjald_core::recording::Transcriber;

    /// The loaded model, kept so a second call for the same model does not reload it.
    pub static LOADED: Mutex<Option<Arc<HviskeEngine>>> = Mutex::new(None);

    /// The live seam: the recording engine calls this on its transcription thread, one utterance at a time.
    pub struct HviskeLive(pub Arc<HviskeEngine>);

    impl TranscriptionEngine for HviskeLive {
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

/// Registers the loaded Parakeet or hviske model as `core`'s live transcriber, and says whether there was one. The
/// recording engine belongs to a core, and the app has several (Settings, the recording screen, ...): choosing an engine
/// through one must not leave the one that records without a transcriber.
pub(crate) fn register_loaded_onnx_engine(core: &SkjaldCore) -> bool {
    #[cfg(feature = "parakeet")]
    {
        let loaded = parakeet_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(engine) = loaded {
            core.recording_set_transcription_engine(Some(Arc::new(parakeet_support::ParakeetLive(engine))));
            return true;
        }
    }
    #[cfg(feature = "hviske")]
    {
        let loaded = hviske_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(engine) = loaded {
            core.recording_set_transcription_engine(Some(Arc::new(hviske_support::HviskeLive(engine))));
            return true;
        }
    }
    let _ = core;
    false
}

/// Held while an ONNX engine registers or loads its model, and while one is freed. Loading is one at a time: the app
/// asks for the saved engine from several places at once (every core it opens, and the start of a recording), and a
/// check-then-load without this started a copy each: two copies of hviske are 1.4 GB, and an iPhone is killed at 2 GB.
static ONNX_LOAD: Mutex<()> = Mutex::new(());

/// Frees the memory of the loaded Parakeet or hviske model (true when something was freed) without unregistering it: the
/// engine loads its model again on the next transcription. The on-device outcome model needs that memory, and a phone
/// cannot hold both.
pub(crate) fn release_loaded_onnx_models() -> bool {
    // Wait for a model that is loading right now: freeing before it finishes would free nothing, and the model would then
    // sit in memory next to whatever the caller is about to load (a write-up at launch did exactly that).
    let _loading = ONNX_LOAD.lock().unwrap_or_else(|e| e.into_inner());
    let mut freed = false;
    #[cfg(feature = "parakeet")]
    {
        let loaded = parakeet_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(engine) = loaded {
            freed |= engine.unload();
        }
    }
    #[cfg(feature = "hviske")]
    {
        let loaded = hviske_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(engine) = loaded {
            freed |= engine.unload();
        }
    }
    freed
}

#[uniffi::export]
impl SkjaldCore {
    /// Which engines this build carries (a build without the ONNX libraries says false).
    pub fn engines_capabilities(&self) -> EnginesCapabilities {
        EnginesCapabilities {
            parakeet: cfg!(feature = "parakeet"),
            diarization: cfg!(feature = "diarization"),
            hviske: cfg!(feature = "hviske"),
        }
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
        #[cfg(feature = "hviske")]
        let hviske_loaded = hviske_support::LOADED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|e| e.model_name().to_string());
        #[cfg(not(feature = "hviske"))]
        let hviske_loaded = None;
        #[cfg(feature = "diarization")]
        let diarization_models_ready = skjald_core::engines::diarization::diarization_models_present(self.host.as_ref()).is_some();
        #[cfg(not(feature = "diarization"))]
        let diarization_models_ready = false;
        EnginesStatus { capabilities: self.engines_capabilities(), parakeet_loaded, hviske_loaded, diarization_models_ready }
    }

    /// Stops a running `engines_hviske_download`; what arrived is kept and the next call continues from it.
    pub fn engines_hviske_cancel_download(&self) {
        if let Some(token) = HVISKE_CANCEL.lock().unwrap().as_ref() {
            token.cancel();
        }
    }

    /// Whether a hviske download is running.
    pub fn engines_hviske_downloading(&self) -> bool {
        skjald_core::engines::hviske::download::is_downloading()
    }

    /// A partner build carries the hviske model inside the app: links it as the model on the device (no copy), so
    /// `engines_hviske_status` says installed. `bundle_path` is the folder in the app bundle. Safe to call at every
    /// launch; returns whether anything changed. A model already on the device is left alone.
    pub fn engines_use_bundled_hviske(&self, bundle_path: String) -> Result<bool, SkjaldError> {
        let models = skjald_core::onboarding::speech::models_dir(self.host.as_ref());
        skjald_core::engines::hviske::link_bundled(
            std::path::Path::new(&bundle_path),
            &models,
            skjald_core::engines::hviske::DEFAULT_HVISKE_MODEL,
        )
        .map_err(SkjaldError::from_display)
    }

    /// Whether the hviske model is on this device (any build: this reads the folder, not the engine).
    pub fn engines_hviske_status(&self) -> HviskeStatus {
        let dir = skjald_core::onboarding::speech::models_dir(self.host.as_ref());
        let state = skjald_core::engines::hviske::status(&dir, skjald_core::engines::hviske::DEFAULT_HVISKE_MODEL);
        HviskeStatus {
            model: skjald_core::engines::hviske::DEFAULT_HVISKE_MODEL.to_string(),
            installed: state.installed,
            missing: state.missing,
        }
    }
}

/// The running hviske download's cancel token, so `engines_hviske_cancel_download` can stop it.
static HVISKE_CANCEL: Mutex<Option<tokio_util::sync::CancellationToken>> = Mutex::new(None);

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Downloads the Danish model for a design partner from the Skjald Cloud service (signed-in account on its
    /// allow list). Resumes a stopped download and checks every file; progress arrives as `model-download-progress`
    /// events (`provider: "hviske"`), the end as `hviske-model-download-complete` or `-error`.
    pub async fn engines_hviske_download(&self) -> HviskeDownloadResult {
        let cancel = tokio_util::sync::CancellationToken::new();
        *HVISKE_CANCEL.lock().unwrap() = Some(cancel.clone());
        let result = skjald_core::engines::hviske::download::download(self.host.as_ref(), &self.pool, &cancel).await;
        *HVISKE_CANCEL.lock().unwrap() = None;
        match result {
            Ok(()) => HviskeDownloadResult { code: "done".into(), message: String::new() },
            Err(e) => HviskeDownloadResult { code: e.code().into(), message: e.message() },
        }
    }

    /// The saved speech-to-text choice, read as it is: nothing is loaded. None before one was saved.
    pub async fn engines_saved_choice(&self) -> Option<SpeechChoice> {
        skjald_core::engines::saved_transcript_choice(&self.pool).await.map(|(provider, model)| SpeechChoice { provider, model })
    }

    /// Loads the Parakeet model `model_name` (downloaded by `download_speech_model`) and registers
    /// it for live transcription and for import. Takes a few seconds the first time. Replaces
    /// whatever engine was registered for either.
    #[allow(unused_variables)]
    pub async fn engines_use_parakeet(&self, model_name: String) -> Result<(), SkjaldError> {
        self.use_parakeet(model_name, true).await
    }

    /// Loads the hviske model `model_name` (copied to the device; there is no download) and registers it
    /// for live transcription and for import, replacing whatever engine was registered for either. Danish
    /// only: a meeting language is ignored.
    #[allow(unused_variables)]
    pub async fn engines_use_hviske(&self, model_name: String) -> Result<(), SkjaldError> {
        self.use_hviske(model_name, true).await
    }

    /// Applies and saves the person's speech-to-text choice: `provider` is `"localWhisper"`, `"parakeet"` or
    /// `"hviske"`. The engine is switched first, so a model that cannot be loaded saves nothing and the
    /// previous engine keeps running. Takes a few seconds the first time.
    pub async fn engines_choose(&self, provider: String, model: String) -> Result<(), SkjaldError> {
        use skjald_core::engines::hviske::PROVIDER_HVISKE;
        use skjald_core::onboarding::speech::{PROVIDER_PARAKEET, PROVIDER_WHISPER};
        match provider.as_str() {
            PROVIDER_HVISKE => self.engines_use_hviske(model.clone()).await?,
            PROVIDER_PARAKEET => self.engines_use_parakeet(model.clone()).await?,
            PROVIDER_WHISPER => {
                crate::speech::enable_whisper(self, Some(model.clone())).await?;
                #[cfg(feature = "hviske")]
                {
                    *hviske_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
                }
                #[cfg(feature = "parakeet")]
                {
                    *parakeet_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
                }
            }
            other => return Err(SkjaldError::Failed { message: format!("Unknown speech engine: {other}") }),
        }
        if provider == PROVIDER_HVISKE {
            // So that switching hviske off returns to the engine the person had.
            skjald_core::engines::remember_choice_before_hviske(&self.pool).await;
        }
        skjald_core::engines::save_transcript_choice(&self.pool, &provider, &model).await.map_err(SkjaldError::from_display)
    }

    /// Switches hviske off: back to the engine chosen before it, or Parakeet's default when none was.
    pub async fn engines_leave_hviske(&self) -> Result<(), SkjaldError> {
        let (provider, model) = skjald_core::engines::choice_before_hviske(&self.pool).await;
        self.engines_choose(provider, model).await
    }

    /// Reads the saved speech-to-text choice and, when it is Parakeet and the model is on the
    /// device, loads and registers it (`engines_use_parakeet`); the same for hviske
    /// (`engines_use_hviske`). Returns the saved provider (`"parakeet"`, `"hviske"`, `"localWhisper"`)
    /// or none when nothing was saved; for Whisper it changes nothing, so the Whisper registration stays
    /// as it is. A saved Parakeet or hviske whose model is not on the device is an error the caller can show.
    pub async fn engines_apply_saved_choice(&self) -> Result<Option<String>, SkjaldError> {
        self.apply_saved_choice(true).await
    }

    /// The same, for launch: registers the saved Parakeet or hviske without loading its model (it loads on first use, or
    /// by `engines_apply_saved_choice` when a recording starts), so an app that is only opened does not hold the model.
    pub async fn engines_apply_saved_choice_lazy(&self) -> Result<Option<String>, SkjaldError> {
        self.apply_saved_choice(false).await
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

impl SkjaldCore {
    async fn apply_saved_choice(&self, eager: bool) -> Result<Option<String>, SkjaldError> {
        let Some((provider, model)) = skjald_core::engines::saved_transcript_choice(&self.pool).await else {
            return Ok(None);
        };
        if provider == skjald_core::onboarding::speech::PROVIDER_PARAKEET {
            self.use_parakeet(model, eager).await?;
        } else if provider == skjald_core::engines::hviske::PROVIDER_HVISKE {
            self.use_hviske(model, eager).await?;
        }
        Ok(Some(provider))
    }

    /// Registers Parakeet for live transcription and import. `eager` loads the model now; otherwise it loads on first use.
    /// One at a time (`ONNX_LOAD`), and an engine already registered under that name is reused, never loaded again.
    #[allow(unused_variables)]
    async fn use_parakeet(&self, model_name: String, eager: bool) -> Result<(), SkjaldError> {
        #[cfg(not(feature = "parakeet"))]
        {
            return Err(SkjaldError::Failed { message: "Parakeet is not part of this build".to_string() });
        }
        #[cfg(feature = "parakeet")]
        {
            use skjald_core::engines::parakeet::ParakeetEngine;
            let models_dir = skjald_core::onboarding::speech::models_dir(self.host.as_ref());
            let name = model_name.clone();
            let engine = tokio::task::spawn_blocking(move || -> anyhow::Result<Arc<ParakeetEngine>> {
                let _loading = ONNX_LOAD.lock().unwrap_or_else(|e| e.into_inner());
                let existing = parakeet_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let engine = match existing {
                    Some(e) if e.model_name() == name => e,
                    _ => {
                        let e = if eager { ParakeetEngine::load(&models_dir, &name)? } else { ParakeetEngine::lazy(&models_dir, &name)? };
                        *parakeet_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
                        e
                    }
                };
                if eager {
                    engine.ensure_loaded()?;
                }
                Ok(engine)
            })
            .await
            .map_err(SkjaldError::from_display)?
            .map_err(SkjaldError::from_display)?;
            self.recording_set_transcription_engine(Some(Arc::new(parakeet_support::ParakeetLive(engine.clone()))));
            skjald_core::importing::set_engine(Some(engine));
            #[cfg(feature = "hviske")]
            {
                // The other ONNX model is no longer used; its weights should not stay in memory.
                *hviske_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
            }
            Ok(())
        }
    }

    /// The same for hviske (Danish only: a meeting language is ignored).
    #[allow(unused_variables)]
    async fn use_hviske(&self, model_name: String, eager: bool) -> Result<(), SkjaldError> {
        #[cfg(not(feature = "hviske"))]
        {
            return Err(SkjaldError::Failed { message: "Danish speech recognition is not part of this build".to_string() });
        }
        #[cfg(feature = "hviske")]
        {
            use skjald_core::engines::hviske::HviskeEngine;
            let models_dir = skjald_core::onboarding::speech::models_dir(self.host.as_ref());
            let name = model_name.clone();
            let engine = tokio::task::spawn_blocking(move || -> anyhow::Result<Arc<HviskeEngine>> {
                let _loading = ONNX_LOAD.lock().unwrap_or_else(|e| e.into_inner());
                let existing = hviske_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let engine = match existing {
                    Some(e) if e.model_name() == name => e,
                    _ => {
                        let e = if eager { HviskeEngine::load(&models_dir, &name)? } else { HviskeEngine::lazy(&models_dir, &name)? };
                        *hviske_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
                        e
                    }
                };
                if eager {
                    engine.ensure_loaded()?;
                }
                Ok(engine)
            })
            .await
            .map_err(SkjaldError::from_display)?
            .map_err(SkjaldError::from_display)?;
            self.recording_set_transcription_engine(Some(Arc::new(hviske_support::HviskeLive(engine.clone()))));
            skjald_core::importing::set_engine(Some(engine));
            #[cfg(feature = "parakeet")]
            {
                *parakeet_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()) = None;
            }
            Ok(())
        }
    }
}
