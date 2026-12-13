//! Speech-to-text on the phone: Whisper (whisper.cpp, Metal and CoreML on Apple hardware) running
//! inside this library, from Rust, so Swift writes no inference code.
//!
//! `speech_engine_enable` registers one engine as the live transcriber of every take, the engine
//! the importer uses, and the "transcribe the rest" seam; `retranscribe` redoes a whole session.
//! The model file is the one onboarding downloads (`<app data>/models/ggml-<name>.bin`). Built
//! without the `whisper` cargo feature every call still exists and says the engine is not in this
//! build, so Swift compiles either way.

use crate::{SkjaldCore, SkjaldError};

/// What the engine is, and what it will run on.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeechEngineStatus {
    /// Whisper is compiled into this library.
    pub available: bool,
    /// "Metal", "CPU", ...: the GPU backend the build has.
    pub backend: String,
    /// Will actually run on the GPU on this device (Metal is refused on the Simulator and Intel Macs).
    pub accelerated: bool,
    /// Registered with the recording engine, the importer and "transcribe the rest".
    pub enabled: bool,
    /// The model file that is in memory right now, if any.
    pub loaded_model: Option<String>,
    /// A model file is on the device, so the first utterance will not fail for lack of one.
    pub model_present: bool,
    /// A sentence for the log or a status line.
    pub detail: String,
}

/// One file run through decode, speech detection and Whisper (the harness and diagnostics).
#[derive(Debug, Clone, uniffi::Record)]
pub struct SpeechFileResult {
    pub text: String,
    pub lines: u64,
    pub audio_seconds: f64,
    /// Seconds from decoding to the last word.
    pub elapsed_seconds: f64,
    /// Audio length divided by the time it took; above 1 is faster than real time.
    pub realtime_factor: f64,
    pub model: String,
    pub backend: String,
}

#[cfg(feature = "whisper")]
mod enabled {
    use super::*;
    use skjald_core::onboarding::speech::models_dir;
    use crate::engines::{batch_routing, ROUTER};
    use skjald_core::engines::routing::{Engine, SpeechEngine};
    use skjald_core::whisper::engine::Backend;
    use skjald_core::whisper::rest::{self, run_transcribe_rest_routed};
    use skjald_core::whisper::service::WhisperService;
    use std::sync::{Arc, Mutex};

    /// "Transcribe the rest": Whisper, or hviske when the meeting is Danish.
    struct RoutedRest(Arc<WhisperService>);

    impl skjald_core::outcome::RestTranscriber for RoutedRest {
        fn transcribe_rest<'a>(
            &'a self,
            pool: &'a sqlx::SqlitePool,
            host: &'a dyn skjald_core::host::Host,
            meeting_id: &'a str,
        ) -> skjald_core::importing::BoxFuture<'a, Result<(), String>> {
            Box::pin(async move {
                let routing = batch_routing();
                run_transcribe_rest_routed(&self.0, Some(&routing), pool, host, meeting_id, None).await
            })
        }
    }

    static SERVICE: Mutex<Option<Arc<WhisperService>>> = Mutex::new(None);

    fn current() -> Option<Arc<WhisperService>> {
        SERVICE.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn status(core: &SkjaldCore) -> SpeechEngineStatus {
        let backend = Backend::compiled();
        let service = current();
        let probe = service.clone().unwrap_or_else(|| WhisperService::new(models_dir(core.host.as_ref()), None));
        let present = probe.resolve_model(None).is_ok();
        let loaded = service.as_ref().and_then(|s| s.engine().loaded_path());
        SpeechEngineStatus {
            available: true,
            backend: backend.as_str().to_string(),
            accelerated: probe.engine().tuning().use_gpu,
            enabled: service.is_some(),
            loaded_model: loaded,
            model_present: present,
            detail: format!("Whisper on {}", probe.engine().tuning().label()),
        }
    }

    /// `take_over`: also register Whisper as the live transcriber and the importer's engine. False leaves those to
    /// whichever engine holds them (Parakeet or hviske) and only registers what only Whisper serves.
    pub async fn enable(core: &SkjaldCore, model: Option<String>, take_over: bool) -> Result<SpeechEngineStatus, SkjaldError> {
        // The model named in settings, when Whisper is the chosen engine.
        let chosen = match model {
            Some(m) => Some(m),
            None => {
                let row: Option<(String, String)> =
                    sqlx::query_as("SELECT provider, model FROM transcript_settings WHERE id = '1'")
                        .fetch_optional(&core.pool)
                        .await
                        .ok()
                        .flatten();
                row.filter(|(p, _)| p == "localWhisper" || p == "whisper").map(|(_, m)| m)
            }
        };
        let service = {
            let mut slot = SERVICE.lock().unwrap_or_else(|e| e.into_inner());
            match slot.as_ref() {
                Some(existing) => {
                    existing.set_default_model(chosen);
                    existing.clone()
                }
                None => {
                    let created = WhisperService::new(models_dir(core.host.as_ref()), chosen);
                    *slot = Some(created.clone());
                    created
                }
            }
        };
        // The saved words (Settings > Language) go into Whisper's prompt. The app enables the engine at launch and
        // at every recording, so a word added in between is there for the next take.
        service.set_vocabulary(skjald_core::dictionary::prompt_terms(&core.pool).await);
        // Whisper is one slot behind the router, which holds the live transcript and the importer and sends each
        // meeting to the engine for its language. `take_over` no longer matters: the router decides.
        let _ = take_over;
        ROUTER.set_engine(Engine::Whisper, Some(service.clone() as Arc<dyn SpeechEngine>));
        ROUTER.set_importer(Engine::Whisper, Some(service.clone() as Arc<dyn skjald_core::importing::ImportEngine>));
        crate::engines::attach_router(core);
        // "Transcribe the rest" and "transcribe again" pick their engine by the meeting's language too.
        crate::outcome::set_rest_transcriber(Some(Arc::new(RoutedRest(service))));
        Ok(status(core))
    }

    /// The names of the other people in the take now running (none clears them).
    pub fn set_attendees(names: Vec<String>) {
        if let Some(service) = current() {
            service.set_attendees(names);
        }
    }

    pub fn disable(core: &SkjaldCore) {
        ROUTER.set_engine(Engine::Whisper, None);
        ROUTER.set_importer(Engine::Whisper, None);
        let a = ROUTER.available();
        if !(a.hviske || a.parakeet) {
            core.recording().set_transcriber(None);
            skjald_core::importing::set_engine(None);
        }
        crate::outcome::set_rest_transcriber(None);
        if let Some(service) = SERVICE.lock().unwrap_or_else(|e| e.into_inner()).take() {
            service.engine().unload();
        }
    }

    /// Frees the model's memory but leaves the engine registered: the next use loads it again. The
    /// on-device outcome model needs that memory (a 4 GB phone cannot hold both), so the app calls
    /// this right before a write-up or an Ask.
    pub fn release() -> bool {
        match current() {
            Some(service) => service.engine().unload(),
            None => false,
        }
    }

    pub async fn preload(core: &SkjaldCore) -> Result<(), SkjaldError> {
        let service = match current() {
            Some(s) => s,
            None => {
                // Loading Whisper's model is not a switch of engine: leave the live transcript to Parakeet or hviske.
                enable(core, None, !crate::engines::register_loaded_onnx_engine(core)).await?;
                crate::engines::sync_routing(core).await;
                current().ok_or_else(|| SkjaldError::from_display("The speech engine is not enabled"))?
            }
        };
        tokio::task::spawn_blocking(move || service.ensure_loaded(None))
            .await
            .map_err(SkjaldError::from_display)?
            .map_err(SkjaldError::from_display)
    }

    pub async fn retranscribe(core: &SkjaldCore, meeting_id: String, language: Option<String>) -> Result<(), SkjaldError> {
        let service = current().ok_or_else(|| SkjaldError::from_display("The speech engine is not enabled"))?;
        if core.recording().state().is_recording {
            return Err(SkjaldError::from_display("Stop the recording before transcribing again."));
        }
        // Fail at once for what can be known now; the rest of the job reports through events.
        let coverage = skjald_core::partial::load_coverage(&core.pool, &meeting_id)
            .await
            .map_err(SkjaldError::from_display)?;
        if coverage.folder.is_none() {
            return Err(SkjaldError::from_display("This session has no saved audio."));
        }
        if rest::is_job_running() {
            return Err(SkjaldError::from_display("Another transcription is already running"));
        }
        // A Danish meeting is read by hviske, which needs no Whisper model; anything else needs one now.
        let routing = batch_routing();
        let stored: Option<String> = sqlx::query_scalar("SELECT transcription_language FROM meetings WHERE id = ?")
            .bind(&meeting_id)
            .fetch_optional(&core.pool)
            .await
            .ok()
            .flatten()
            .flatten();
        let by_hviske = routing.hviske.is_some() && routing.decide_for(language.as_deref(), stored.as_deref()).engine == Engine::Hviske;
        if !by_hviske {
            service.resolve_model(None).map_err(SkjaldError::from_display)?;
        }
        let pool = core.pool.clone();
        let host = core.host.clone();
        tokio::spawn(async move {
            // Errors reach the screen as `retranscription-error`; `run_retranscribe_routed` emits it.
            let _ = rest::run_retranscribe_routed(&service, Some(&routing), &pool, host.as_ref(), &meeting_id, language).await;
        });
        Ok(())
    }

    pub fn cancel() {
        if let Some(service) = current() {
            service.cancel();
        }
    }

    pub async fn transcribe_file(
        path: String,
        language: Option<String>,
        model: Option<String>,
    ) -> Result<SpeechFileResult, SkjaldError> {
        let service = current().ok_or_else(|| SkjaldError::from_display("The speech engine is not enabled"))?;
        tokio::task::spawn_blocking(move || -> Result<SpeechFileResult, String> {
            let started = std::time::Instant::now();
            service.reset_cancel();
            let quiet = |_: &str, _: u32, _: &str| true;
            let (segments, duration, _) = service.prepare_file(std::path::Path::new(&path), &quiet).map_err(|e| e.to_string())?;
            service.ensure_loaded(model.as_deref()).map_err(|e| e.to_string())?;
            let lines = service
                .transcribe_segments_with_prompt(&segments, language.as_deref(), service.vocabulary_prompt(), |_, _, _| true)
                .map_err(|e| e.to_string())?;
            let elapsed = started.elapsed().as_secs_f64();
            Ok(SpeechFileResult {
                text: lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" "),
                lines: lines.len() as u64,
                audio_seconds: duration,
                elapsed_seconds: elapsed,
                realtime_factor: if elapsed > 0.0 { duration / elapsed } else { 0.0 },
                model: service.engine().loaded_path().unwrap_or_default(),
                // What it actually ran on: the build may have Metal and the machine not.
                backend: if service.engine().tuning().use_gpu { Backend::compiled().as_str() } else { "CPU" }.to_string(),
            })
        })
        .await
        .map_err(SkjaldError::from_display)?
        .map_err(SkjaldError::from_display)
    }
}

#[cfg(not(feature = "whisper"))]
mod enabled {
    use super::*;

    const ABSENT: &str = "Speech-to-text is not part of this build";

    pub fn status(_: &SkjaldCore) -> SpeechEngineStatus {
        SpeechEngineStatus {
            available: false,
            backend: "none".into(),
            accelerated: false,
            enabled: false,
            loaded_model: None,
            model_present: false,
            detail: ABSENT.into(),
        }
    }

    pub async fn enable(_: &SkjaldCore, _: Option<String>, _: bool) -> Result<SpeechEngineStatus, SkjaldError> {
        Err(SkjaldError::from_display(ABSENT))
    }

    pub fn disable(_: &SkjaldCore) {}

    pub fn set_attendees(_: Vec<String>) {}

    pub fn release() -> bool {
        false
    }

    pub async fn preload(_: &SkjaldCore) -> Result<(), SkjaldError> {
        Err(SkjaldError::from_display(ABSENT))
    }

    pub async fn retranscribe(_: &SkjaldCore, _: String, _: Option<String>) -> Result<(), SkjaldError> {
        Err(SkjaldError::from_display(ABSENT))
    }

    pub fn cancel() {}

    pub async fn transcribe_file(_: String, _: Option<String>, _: Option<String>) -> Result<SpeechFileResult, SkjaldError> {
        Err(SkjaldError::from_display(ABSENT))
    }
}

/// Hands Whisper the names of the other people in the take being recorded, so it spells them as written in the
/// calendar. An empty list clears them (a take that starts, or one that has ended).
pub(crate) fn set_attendees(names: Vec<String>) {
    enabled::set_attendees(names);
}

/// Switches to Whisper for good (`engines_choose`): takes over live and import transcription whatever is loaded.
pub(crate) async fn enable_whisper(core: &SkjaldCore, model: Option<String>) -> Result<SpeechEngineStatus, SkjaldError> {
    enabled::enable(core, model, true).await
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Registers Whisper as the live transcriber of every take, the importer's engine and the
    /// "transcribe the rest" seam. Cheap: the model is loaded on first use (or `speech_engine_preload`).
    /// `model` names a catalog model ("small-q5_1"); `None` uses the one chosen in settings, else the
    /// best one on the device. Call once after opening the core.
    ///
    /// When Parakeet or hviske is loaded it keeps the live transcript and the importer: calling this (the app does,
    /// at launch, at every recording and before "transcribe the rest") must not hand them back to Whisper. Whisper
    /// still gets its "transcribe the rest" seam. `engines_choose("localWhisper", ...)` is what switches back.
    pub async fn speech_engine_enable(&self, model: Option<String>) -> Result<SpeechEngineStatus, SkjaldError> {
        // The recording engine is per core: the router goes on this one too, so the core that records has the engines
        // whichever core they were registered through.
        let take_over = !crate::engines::register_loaded_onnx_engine(self);
        let status = enabled::enable(self, model, take_over).await?;
        crate::engines::sync_routing(self).await;
        Ok(status)
    }

    /// Unregisters it and frees the model.
    pub fn speech_engine_disable(&self) {
        enabled::disable(self);
    }

    /// Frees the speech model's memory (true when it was loaded); it loads again on next use. Call it
    /// before running the on-device outcome model. Covers Whisper and the Danish hviske model: a phone cannot hold the
    /// outcome model next to either (on an iPhone 13 the app was killed for passing 2 GB).
    pub fn speech_engine_release(&self) -> bool {
        let whisper = enabled::release();
        let onnx = crate::engines::release_loaded_onnx_models();
        whisper || onnx
    }

    pub fn speech_engine_status(&self) -> SpeechEngineStatus {
        enabled::status(self)
    }

    /// Loads the model now (a second or two on a phone), so the first words of a take are not late.
    /// Fails with a plain message when no speech model is on the device.
    pub async fn speech_engine_preload(&self) -> Result<(), SkjaldError> {
        enabled::preload(self).await
    }

    /// Transcribes the whole recording again and replaces the transcript. Returns once the job has
    /// started (or failed to); progress, the end and failures are the `retranscription-progress`,
    /// `retranscription-complete` (`mode: "full"`) and `retranscription-error` events. `language`
    /// is a code ("da"), or none for automatic.
    pub async fn retranscribe(&self, meeting_id: String, language: Option<String>) -> Result<(), SkjaldError> {
        // Skjald Cloud (chosen and connected) transcribes it, so no speech engine is needed on the device.
        if skjald_core::cloud::run::processor_for_meeting(&self.pool, &meeting_id).await.is_some() {
            if self.recording().state().is_recording {
                return Err(SkjaldError::from_display("Stop the recording before transcribing again."));
            }
            let env = skjald_core::cloud::jobs::JobEnv::new(crate::outcome::outcome_env(self));
            return match skjald_core::cloud::jobs::start_retranscribe(&env, &self.pool, &meeting_id, language).await {
                Ok(true) => Ok(()),
                Ok(false) => Err(SkjaldError::from_display("Another transcription is already running")),
                Err(message) => Err(SkjaldError::Failed { message }),
            };
        }
        enabled::retranscribe(self, meeting_id, language).await
    }

    /// Stops a running "transcribe again" / "transcribe the rest" at its next utterance.
    pub fn retranscribe_cancel(&self) {
        enabled::cancel();
    }

    /// Runs one audio file through decoding, speech detection and Whisper and returns the words
    /// with the real-time factor. Nothing is saved. For the test harness and diagnostics.
    pub async fn speech_transcribe_file(
        &self,
        path: String,
        language: Option<String>,
        model: Option<String>,
    ) -> Result<SpeechFileResult, SkjaldError> {
        enabled::transcribe_file(path, language, model).await
    }
}
