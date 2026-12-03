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

    /// The loaded model, kept so a second call for the same model does not reload 670 MB.
    pub static LOADED: Mutex<Option<Arc<ParakeetEngine>>> = Mutex::new(None);
}

#[cfg(feature = "hviske")]
mod hviske_support {
    use super::*;
    use skjald_core::engines::hviske::HviskeEngine;

    /// The registered model (loaded or not), kept so a second call for the same model does not load it again.
    pub static LOADED: Mutex<Option<Arc<HviskeEngine>>> = Mutex::new(None);
}

/// The one live transcriber and importer. Whisper, hviske and Parakeet are slots behind it; the meeting's language
/// picks the slot per utterance (`skjald_core::engines::routing`). Process-wide like the engines' own statics.
pub(crate) static ROUTER: std::sync::LazyLock<Arc<skjald_core::engines::routing::Router>> =
    std::sync::LazyLock::new(skjald_core::engines::routing::Router::new);
static ROUTED_IMPORT: std::sync::LazyLock<Arc<skjald_core::engines::routing::RoutedImport>> =
    std::sync::LazyLock::new(|| skjald_core::engines::routing::RoutedImport::new(ROUTER.clone()));

/// Puts the router on `core`'s recording engine and on the importer, when any engine is registered. The recording engine
/// belongs to a core and the app has several (Settings, the recording screen, ...): whichever core registered an engine,
/// the one that records must have the router. With nothing registered it leaves the slots alone, so a build or a moment
/// with no speech model still says so the way it always did.
pub(crate) fn attach_router(core: &SkjaldCore) -> bool {
    let a = ROUTER.available();
    if !(a.whisper || a.hviske || a.parakeet) {
        return false;
    }
    core.recording().set_transcriber(Some(ROUTER.clone() as Arc<dyn skjald_core::recording::Transcriber>));
    skjald_core::importing::set_engine(Some(ROUTED_IMPORT.clone() as Arc<dyn skjald_core::importing::ImportEngine>));
    true
}

/// Reads the routing settings (the engine chosen, "Use hviske for Danish", the spoken language) into the router.
pub(crate) async fn sync_routing(core: &SkjaldCore) {
    ROUTER.set_preferences(skjald_core::engines::routing_preferences(&core.pool).await);
    ROUTER.set_spoken_language(Some(skjald_core::settings::store::spoken_language(&core.host.app_data_dir())));
}

/// The router and, for a job that reads segments, the hviske engine if one is registered: what "transcribe again" and
/// "transcribe the rest" pick their engine from.
#[allow(dead_code)] // used by the Whisper build only
pub(crate) fn batch_routing() -> skjald_core::engines::routing::BatchRouting {
    #[cfg(feature = "hviske")]
    let hviske = hviske_support::LOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .map(|e| e as Arc<dyn skjald_core::engines::routing::SegmentEngine>);
    #[cfg(not(feature = "hviske"))]
    let hviske = None;
    skjald_core::engines::routing::BatchRouting { router: ROUTER.clone(), hviske }
}

/// Whether an ONNX engine is registered (and so the router, not Whisper alone, holds the live transcript).
pub(crate) fn register_loaded_onnx_engine(core: &SkjaldCore) -> bool {
    attach_router(core);
    let a = ROUTER.available();
    a.parakeet || a.hviske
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

    /// Loads the hviske model `model_name` (copied to the device; there is no download) and registers it next to
    /// Whisper: Danish meetings are read by it, other languages by Whisper (`engines_route_preview`). It is not the
    /// engine for everything any more, and a meeting language is no longer ignored.
    #[allow(unused_variables)]
    pub async fn engines_use_hviske(&self, model_name: String) -> Result<(), SkjaldError> {
        self.use_hviske(model_name, true).await?;
        sync_routing(self).await;
        Ok(())
    }

    /// Applies and saves the person's speech-to-text choice: `provider` is `"localWhisper"` or `"parakeet"`. The engine is
    /// switched first, so a model that cannot be loaded saves nothing and the previous engine keeps running. Takes a few
    /// seconds the first time. `"hviske"` is the old way to switch Danish recognition on: it now means "Use hviske for
    /// Danish" (`engines_set_hviske_for_danish`) and leaves the chosen engine as it is.
    pub async fn engines_choose(&self, provider: String, model: String) -> Result<(), SkjaldError> {
        use skjald_core::engines::hviske::PROVIDER_HVISKE;
        use skjald_core::onboarding::speech::{PROVIDER_PARAKEET, PROVIDER_WHISPER};
        match provider.as_str() {
            PROVIDER_HVISKE => return self.engines_set_hviske_for_danish(true).await,
            PROVIDER_PARAKEET => self.engines_use_parakeet(model.clone()).await?,
            PROVIDER_WHISPER => {
                crate::speech::enable_whisper(self, Some(model.clone())).await?;
                #[cfg(feature = "parakeet")]
                {
                    // Parakeet is no longer chosen: its weights should not stay in memory, nor its slot answer.
                    let old = parakeet_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()).take();
                    if let Some(old) = old {
                        old.unload();
                    }
                    ROUTER.set_engine(skjald_core::engines::routing::Engine::Parakeet, None);
                    ROUTER.set_importer(skjald_core::engines::routing::Engine::Parakeet, None);
                }
            }
            other => return Err(SkjaldError::Failed { message: format!("Unknown speech engine: {other}") }),
        }
        skjald_core::engines::save_transcript_choice(&self.pool, &provider, &model).await.map_err(SkjaldError::from_display)?;
        sync_routing(self).await;
        Ok(())
    }

    /// "Use hviske for Danish". On: the model is registered (it loads when a Danish meeting needs it); off: it is freed.
    /// Fails when it is turned on and the model is not on this device, so the switch can go back.
    pub async fn engines_set_hviske_for_danish(&self, on: bool) -> Result<(), SkjaldError> {
        if on {
            self.use_hviske(skjald_core::engines::hviske::DEFAULT_HVISKE_MODEL.to_string(), false).await?;
        }
        skjald_core::engines::set_hviske_for_danish(&self.pool, on).await.map_err(SkjaldError::from_display)?;
        if !on {
            #[cfg(feature = "hviske")]
            {
                let loaded = hviske_support::LOADED.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(engine) = loaded {
                    engine.unload();
                }
            }
        }
        sync_routing(self).await;
        Ok(())
    }

    pub async fn engines_hviske_for_danish(&self) -> bool {
        skjald_core::engines::hviske_for_danish(&self.pool).await
    }

    /// Switches "Use hviske for Danish" off (the old name for it).
    pub async fn engines_leave_hviske(&self) -> Result<(), SkjaldError> {
        self.engines_set_hviske_for_danish(false).await
    }

    /// Which engine would read a meeting in `language` (a code, or none for auto-detect), and the label for it ("DA ·
    /// hviske"). Loads nothing. While a take runs, auto-detect follows what Whisper has heard.
    pub fn engines_route_preview(&self, language: Option<String>) -> RoutePreview {
        RoutePreview::from_route(language.as_deref(), &ROUTER.preview(language.as_deref()))
    }

    /// The same, loading the engine that will read (and freeing the idle one on a small phone) so the first words of the
    /// take are not late. Blocking work runs off the async thread.
    pub async fn engines_prepare_take(&self, language: Option<String>) -> RoutePreview {
        sync_routing(self).await;
        attach_router(self);
        let lang = language.clone();
        let route = tokio::task::spawn_blocking(move || {
            let _loading = ONNX_LOAD.lock().unwrap_or_else(|e| e.into_inner());
            ROUTER.prepare(lang.as_deref())
        })
        .await
        .unwrap_or_else(|_| ROUTER.preview(language.as_deref()));
        RoutePreview::from_route(language.as_deref(), &route)
    }

    /// The device's RAM in MiB, as it reports it. Decides whether Whisper and hviske may both stay in memory (only on an
    /// 8 GB class phone); on anything smaller, or unknown, the one that is not reading is freed.
    pub fn engines_set_device_ram_mib(&self, mib: u64) {
        ROUTER.set_device_ram_mib(Some(mib));
    }

    /// Registers the engines the settings call for: Parakeet when it is the saved choice (and loads it), hviske when
    /// "Use hviske for Danish" is on and its model is on the device (registered, never loaded here: it loads when a
    /// Danish meeting needs it). A device that still says "hviske" is moved to Whisper plus that switch. Returns the saved
    /// provider (`"parakeet"`, `"localWhisper"`) or none when nothing was saved. A saved Parakeet whose model is not on the
    /// device is an error the caller can show.
    pub async fn engines_apply_saved_choice(&self) -> Result<Option<String>, SkjaldError> {
        self.apply_saved_choice(true).await
    }

    /// The same, for launch: registers the saved Parakeet without loading its model (it loads on first use, or when a
    /// recording starts), so an app that is only opened does not hold the model.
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

    /// Whether the owner has taught Skjald their own voice (a voice print on the fixed "Me" speaker).
    pub async fn own_voice_known(&self) -> Result<bool, SkjaldError> {
        skjald_core::engines::voiceprint::own_voice_known(&self.pool).await.map_err(SkjaldError::from_display)
    }

    /// Teaches Skjald the owner's own voice from a take of them reading a prompt (16 kHz mono samples).
    /// The error text is a sentence for the person (too short, too quiet, Remember voices off).
    #[allow(unused_variables)]
    pub async fn own_voice_enroll(&self, samples: Vec<f32>) -> Result<(), SkjaldError> {
        #[cfg(feature = "diarization")]
        {
            skjald_core::engines::voiceprint::enroll_own_voice(self.host.as_ref(), &self.pool, samples)
                .await
                .map_err(SkjaldError::from_display)
        }
        #[cfg(not(feature = "diarization"))]
        {
            Err(SkjaldError::Failed { message: "Speaker recognition is not part of this build".to_string() })
        }
    }

    /// Removes the owner's voice print and the samples behind it.
    pub async fn own_voice_forget(&self) -> Result<(), SkjaldError> {
        skjald_core::engines::voiceprint::forget_own_voice(&self.pool).await.map_err(SkjaldError::from_display)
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
        // A device that still says "hviske" (the engine for everything) becomes Whisper plus the Danish switch.
        if skjald_core::engines::migrate_legacy_hviske_choice(&self.pool).await {
            skjald_core::diag::note("engine", "launch: the old hviske-for-everything choice is now Whisper plus \"Use hviske for Danish\"");
        }
        let saved = skjald_core::engines::saved_transcript_choice(&self.pool).await;
        // hviske is registered (never loaded here) when its switch is on and its model is on the device. A missing model is
        // not an error to show: Danish is then read by Whisper, with a note on the recording screen.
        if skjald_core::engines::hviske_for_danish(&self.pool).await {
            let _ = self.use_hviske(skjald_core::engines::hviske::DEFAULT_HVISKE_MODEL.to_string(), false).await;
        }
        let Some((provider, model)) = saved else {
            sync_routing(self).await;
            attach_router(self);
            return Ok(None);
        };
        if provider == skjald_core::onboarding::speech::PROVIDER_PARAKEET {
            self.use_parakeet(model, eager).await?;
        }
        sync_routing(self).await;
        attach_router(self);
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
            use skjald_core::engines::routing::{Engine, SpeechEngine};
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
            ROUTER.set_engine(Engine::Parakeet, Some(engine.clone() as Arc<dyn SpeechEngine>));
            ROUTER.set_importer(Engine::Parakeet, Some(engine));
            attach_router(self);
            #[cfg(feature = "hviske")]
            {
                // Parakeet reads everything now: hviske's weights should not stay in memory.
                let loaded = hviske_support::LOADED.lock().unwrap_or_else(|p| p.into_inner()).clone();
                if let Some(h) = loaded {
                    h.unload();
                }
            }
            Ok(())
        }
    }

    /// Registers hviske next to Whisper. It loads on first use (`eager` loads it now). Same one-at-a-time rule as Parakeet.
    #[allow(unused_variables)]
    async fn use_hviske(&self, model_name: String, eager: bool) -> Result<(), SkjaldError> {
        #[cfg(not(feature = "hviske"))]
        {
            return Err(SkjaldError::Failed { message: "Danish speech recognition is not part of this build".to_string() });
        }
        #[cfg(feature = "hviske")]
        {
            use skjald_core::engines::hviske::HviskeEngine;
            use skjald_core::engines::routing::{Engine, SpeechEngine};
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
            ROUTER.set_engine(Engine::Hviske, Some(engine.clone() as Arc<dyn SpeechEngine>));
            ROUTER.set_importer(Engine::Hviske, Some(engine));
            attach_router(self);
            Ok(())
        }
    }
}

/// Who would read a meeting, as the recording screen shows it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RoutePreview {
    /// "localWhisper", "hviske" or "parakeet".
    pub engine: String,
    /// "Whisper", "hviske" or "Parakeet".
    pub engine_name: String,
    /// The small label: "DA · hviske", "AUTO · Whisper". Parakeet always says AUTO.
    pub label: String,
    /// Why the engine is not the one that was wanted (a sentence), if it is not.
    pub note: Option<String>,
}

impl RoutePreview {
    fn from_route(requested: Option<&str>, route: &skjald_core::engines::routing::Route) -> Self {
        // In auto-detect the label follows what Whisper has heard: the router's preview already routed on it, and
        // a Danish route says Danish.
        let detected = if skjald_core::engines::routing::normalize_language(requested).is_none() { route.language.as_deref() } else { None };
        RoutePreview {
            engine: route.engine.provider().to_string(),
            engine_name: route.engine.label().to_string(),
            label: skjald_core::engines::routing::route_label(requested, detected, route),
            note: route.note.map(|n| n.text().to_string()),
        }
    }
}
