//! Onboarding and models: first launch, model recommendation and download.
//!
//! Owned by the "onboarding" feature. Thin wrappers over `skjald_core::onboarding`.
//!
//! Downloads are long calls: `download_speech_model` and `download_builtin_model` return when the
//! model is on disk (or fail), and push progress through the event listener while they run, with
//! the same events the desktop app emits: `model-download-progress` / `-complete` / `-error`
//! (Whisper), `parakeet-model-download-progress` / `-complete` / `-error` (Parakeet) and
//! `builtin-ai-download-progress` (the outcome model). A cancelled download throws an error whose
//! message starts with `CANCELLED:`; the partial file is kept so the next attempt resumes.

use std::path::PathBuf;
use std::sync::Arc;

use skjald_core::onboarding as ob;
use skjald_core::onboarding::builtin_ai::manager::{ModelManager, ModelStatus as BuiltinStatus};
use skjald_core::onboarding::speech::{self, SpeechModelStatus};
use tokio::sync::OnceCell;

use crate::{SkjaldCore, SkjaldError};

// --- Status ---------------------------------------------------------------------------------

/// The saved onboarding state. The field names follow the desktop app's saved record.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OnboardingStatus {
    pub version: String,
    pub completed: bool,
    /// The step the person had reached (1 = welcome; anything past 1 is the model download).
    pub current_step: u8,
    /// "downloaded" | "not_downloaded" | "downloading" for the speech model (the field name
    /// predates per-engine selection and is kept for compatibility).
    pub parakeet: String,
    /// "downloaded" | "not_downloaded" | "skipped" for the outcome model.
    pub summary: String,
    pub selected_summary_model: Option<String>,
    pub selected_transcript_provider: Option<String>,
    pub selected_transcript_model: Option<String>,
    /// "phone" or "cloud_only": the first-run "Where should Skjald do the work?" choice. Nothing
    /// until Continue was pressed there (`onboarding_set_first_run_choice`).
    #[uniffi(default = None)]
    pub first_run_choice: Option<String>,
}

impl From<ob::OnboardingStatus> for OnboardingStatus {
    fn from(s: ob::OnboardingStatus) -> Self {
        OnboardingStatus {
            version: s.version,
            completed: s.completed,
            current_step: s.current_step,
            parakeet: s.model_status.parakeet,
            summary: s.model_status.summary,
            selected_summary_model: s.model_status.selected_summary_model,
            selected_transcript_provider: s.model_status.selected_transcript_provider,
            selected_transcript_model: s.model_status.selected_transcript_model,
            first_run_choice: s.first_run_choice,
        }
    }
}

impl From<OnboardingStatus> for ob::OnboardingStatus {
    fn from(s: OnboardingStatus) -> Self {
        ob::OnboardingStatus {
            version: s.version,
            completed: s.completed,
            current_step: s.current_step,
            model_status: ob::ModelStatus {
                parakeet: s.parakeet,
                summary: s.summary,
                selected_summary_model: s.selected_summary_model,
                selected_transcript_provider: s.selected_transcript_provider,
                selected_transcript_model: s.selected_transcript_model,
            },
            first_run_choice: s.first_run_choice,
            last_updated: String::new(), // stamped by the core on save
        }
    }
}

/// What the device should download, by its RAM.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ModelRecommendation {
    /// "localWhisper" or "parakeet".
    pub transcript_provider: String,
    pub transcript_model: String,
    /// The outcome model, e.g. "qwen3.5:2b".
    pub summary_model: String,
}

/// The recommended speech and outcome models for an iPhone or iPad with `ram_mib` MiB of RAM
/// (`ProcessInfo.processInfo.physicalMemory / 1_048_576`). Devices report less than their marketed
/// RAM, so the thresholds are in MiB: below 5 GiB gets the small models.
#[uniffi::export]
pub fn recommended_models(ram_mib: u64) -> ModelRecommendation {
    let class = ob::device_class::device_class(ram_mib);
    let (provider, model) = class.default_speech(ram_mib);
    ModelRecommendation {
        transcript_provider: provider.to_string(),
        transcript_model: model.to_string(),
        summary_model: class.default_summary(ram_mib).to_string(),
    }
}

/// `recommended_models` for a phone set to `language` ("da", "da-DK", "en-US"). The language no longer changes the speech
/// model (below a "6 GB" device every language gets Whisper small); it is kept so the callers need not change.
#[uniffi::export]
pub fn recommended_models_for_language(ram_mib: u64, language: String) -> ModelRecommendation {
    let (provider, model) = ob::config::recommend_ios_transcript_engine_for(ram_mib, &language);
    ModelRecommendation {
        transcript_provider: provider.to_string(),
        transcript_model: model.to_string(),
        summary_model: ob::builtin_ai::recommend_ios_summary_model(ram_mib).to_string(),
    }
}

/// What a device can honestly be asked to do, from its reported memory (`device_class`, classes A to E of the
/// release review). D and E are too small to process meetings on the device: they record, and the work goes to Cloud.
#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceClassInfo {
    /// "A" to "E".
    pub class_letter: String,
    /// False for D and E: no live transcription or write-up on the device.
    pub processes_on_device: bool,
    /// True for C, D and E: long meetings are better in Cloud.
    pub cloud_recommended: bool,
    /// True for D and E: the device is meant to get the small free Cloud allowance (the service decides what it grants).
    pub free_cloud_allowance: bool,
}

/// The class of a device that reports `ram_mib` MiB (`ProcessInfo.processInfo.physicalMemory / 1_048_576`).
#[uniffi::export]
pub fn device_class_info(ram_mib: u64) -> DeviceClassInfo {
    let class = ob::device_class::device_class(ram_mib);
    DeviceClassInfo {
        class_letter: class.letter().to_string(),
        processes_on_device: class.processes_on_device(),
        cloud_recommended: class.cloud_recommended(),
        free_cloud_allowance: class.free_cloud_allowance(),
    }
}

/// Whether the large speech model should carry a warning in Models on a device with `ram_mib`: it is not the default below
/// a "6 GB" device.
#[uniffi::export]
pub fn large_speech_needs_warning(ram_mib: u64) -> bool {
    ob::config::ios_large_speech_needs_warning(ram_mib)
}

/// The least RAM (MiB, as the device reports it) a model is offered on, or nothing for one that runs on any
/// supported device. `provider` is "builtin-ai", "localWhisper" or "parakeet". The numbers are the tiers the
/// recommendation uses (`ios_min_ram_mib`, `ios_min_ram_mib_for_transcript`), not measured limits.
#[uniffi::export]
pub fn model_min_ram_mib(provider: String, name: String) -> Option<u64> {
    match provider.as_str() {
        "builtin-ai" => ob::builtin_ai::ios_min_ram_mib(&name),
        "localWhisper" => ob::config::ios_min_ram_mib_for_transcript(&name),
        _ => None,
    }
}

// --- Speech models --------------------------------------------------------------------------

#[derive(Debug, Clone, uniffi::Enum)]
pub enum ModelState {
    Available,
    Missing,
    /// 0 to 100.
    Downloading { percent: u8 },
    /// On disk but not whole; delete or retry.
    Corrupted,
    Error { message: String },
}

impl From<SpeechModelStatus> for ModelState {
    fn from(s: SpeechModelStatus) -> Self {
        match s {
            SpeechModelStatus::Available => ModelState::Available,
            SpeechModelStatus::Missing => ModelState::Missing,
            SpeechModelStatus::Downloading { percent } => ModelState::Downloading { percent },
            SpeechModelStatus::Corrupted => ModelState::Corrupted,
        }
    }
}

impl From<BuiltinStatus> for ModelState {
    fn from(s: BuiltinStatus) -> Self {
        match s {
            BuiltinStatus::NotDownloaded => ModelState::Missing,
            BuiltinStatus::Downloading { progress } => ModelState::Downloading { percent: progress },
            BuiltinStatus::Available => ModelState::Available,
            BuiltinStatus::Corrupted { .. } => ModelState::Corrupted,
            BuiltinStatus::Error(message) => ModelState::Error { message },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ModelRecord {
    /// "localWhisper", "parakeet" or "builtin-ai".
    pub provider: String,
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub size_mb: u32,
    pub state: ModelState,
}

fn speech_error(message: String) -> SkjaldError {
    SkjaldError::Failed { message }
}

fn dir_of(core: &SkjaldCore) -> PathBuf {
    speech::models_dir(core.host.as_ref())
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Whether onboarding has not been completed, so the app should show it.
    pub fn onboarding_needed(&self) -> bool {
        use skjald_core::host::Host;
        ob::needs_onboarding(&self.host.app_data_dir())
    }

    /// The saved status, or nothing if onboarding has never been saved.
    pub fn onboarding_status(&self) -> Option<OnboardingStatus> {
        use skjald_core::host::Host;
        ob::load_status(&self.host.app_data_dir()).map(Into::into)
    }

    pub fn save_onboarding_status(&self, status: OnboardingStatus) -> Result<(), SkjaldError> {
        use skjald_core::host::Host;
        ob::save_status(&self.host.app_data_dir(), &status.into()).map_err(SkjaldError::from_display)
    }

    /// Forgets the saved status, so onboarding starts again on the next launch.
    pub fn reset_onboarding(&self) -> Result<(), SkjaldError> {
        use skjald_core::host::Host;
        ob::reset_status(&self.host.app_data_dir()).map_err(SkjaldError::from_display)
    }

    /// Records the first-run choice, `"phone"` or `"cloud_only"`, written when Continue is pressed on
    /// the "Where should Skjald do the work?" screen (and nowhere earlier, so a relaunch on that screen
    /// shows it again with nothing selected). Read back as `OnboardingStatus.first_run_choice`.
    ///
    /// "cloud_only" also stores the write-ups mode "cloud_only" (so a take waits for Cloud and the plan sheet opens
    /// at the first Done); "phone" puts the mode back to Device only if Cloud only was stored.
    pub async fn onboarding_set_first_run_choice(&self, choice: String) -> Result<(), SkjaldError> {
        use skjald_core::host::Host;
        ob::apply_first_run_choice(&self.pool, &self.host.app_data_dir(), &choice).await.map_err(SkjaldError::from_display)
    }

    /// The sessions recorded before a speech model was on the device, oldest first: their
    /// transcript failed for want of a model and their audio is still here. Once the model has
    /// arrived, `transcribe_rest` then `write_outcome` finishes each of them.
    pub async fn onboarding_sessions_waiting_for_model(&self) -> Result<Vec<String>, SkjaldError> {
        ob::sessions_waiting_for_model(&self.pool).await.map_err(SkjaldError::from_display)
    }

    /// Saves the model choices and marks onboarding complete. `summary_model` of `None` means the
    /// outcome model is set up later in Settings. When no speech model is given, the one
    /// recommended for `device_ram_mib` is recorded.
    pub async fn complete_onboarding(
        &self,
        summary_model: Option<String>,
        transcript_provider: Option<String>,
        transcript_model: Option<String>,
        device_ram_mib: u64,
    ) -> Result<(), SkjaldError> {
        use skjald_core::host::Host;
        let fallback = ob::config::recommend_ios_transcript_engine(device_ram_mib);
        ob::complete_onboarding(
            &self.pool,
            &self.host.app_data_dir(),
            summary_model.as_deref(),
            transcript_provider.as_deref(),
            transcript_model.as_deref(),
            fallback,
        )
        .await
        .map_err(SkjaldError::from_display)
    }

    // --- Whisper and Parakeet --------------------------------------------------------------

    /// The speech models of a provider ("localWhisper" or "parakeet") and where each stands.
    pub fn speech_models(&self, provider: String) -> Result<Vec<ModelRecord>, SkjaldError> {
        let dir = dir_of(self);
        let infos = match provider.as_str() {
            speech::PROVIDER_WHISPER => speech::list_whisper_models(&dir),
            speech::PROVIDER_PARAKEET => speech::list_parakeet_models(&dir),
            other => return Err(speech_error(format!("Unknown speech provider: {other}"))),
        };
        Ok(infos
            .into_iter()
            .map(|m| ModelRecord {
                provider: m.provider,
                display_name: m.name.clone(),
                name: m.name,
                description: m.description,
                size_mb: m.size_mb,
                state: m.status.into(),
            })
            .collect())
    }

    /// Whether this speech model is on disk and whole.
    pub fn speech_model_ready(&self, provider: String, name: String) -> bool {
        speech::is_model_available(&dir_of(self), &provider, &name)
    }

    /// Downloads a speech model; returns when it is on disk. Progress arrives as events.
    pub async fn download_speech_model(&self, provider: String, name: String) -> Result<(), SkjaldError> {
        speech::download_model(self.host.as_ref(), &provider, &name).await.map_err(speech_error)
    }

    /// Retry after a failure: deletes a corrupted copy first, resumes a clean partial one.
    pub async fn retry_speech_model_download(&self, provider: String, name: String) -> Result<(), SkjaldError> {
        speech::retry_download(self.host.as_ref(), &provider, &name).await.map_err(speech_error)
    }

    /// Stops a running download (keeps the partial file). Returns whether one was running.
    pub fn cancel_speech_download(&self, provider: String, name: String) -> bool {
        speech::cancel_download(&provider, &name)
    }

    pub async fn delete_speech_model(&self, provider: String, name: String) -> Result<(), SkjaldError> {
        speech::delete_model(&dir_of(self), &provider, &name).await.map_err(SkjaldError::from_display)
    }

    /// `<app data>/models`, where the speech and outcome models live.
    pub fn models_directory(&self) -> String {
        dir_of(self).to_string_lossy().into_owned()
    }

    // --- Built-in AI (the on-device outcome model) ----------------------------------------

    /// The outcome models and where each stands.
    pub async fn builtin_models(&self) -> Result<Vec<ModelRecord>, SkjaldError> {
        let manager = self.builtin_manager().await?;
        Ok(manager
            .list_models()
            .await
            .into_iter()
            .map(|m| ModelRecord {
                provider: "builtin-ai".to_string(),
                name: m.name,
                display_name: m.display_name,
                description: m.description,
                size_mb: m.size_mb as u32,
                state: m.status.into(),
            })
            .collect())
    }

    /// Whether the outcome model is on disk and whole. `refresh` rescans the folder first.
    pub async fn builtin_model_ready(&self, name: String, refresh: bool) -> Result<bool, SkjaldError> {
        Ok(self.builtin_manager().await?.is_model_ready(&name, refresh).await)
    }

    /// The best outcome model already on disk, or nothing.
    pub async fn best_builtin_model(&self) -> Result<Option<String>, SkjaldError> {
        let manager = self.builtin_manager().await?;
        ob::builtin_ai::best_available_model(&manager).await.map_err(SkjaldError::from_display)
    }

    /// Downloads an outcome model; returns when it is on disk and validated.
    pub async fn download_builtin_model(&self, name: String) -> Result<(), SkjaldError> {
        let manager = self.builtin_manager().await?;
        ob::builtin_ai::download_with_events(&manager, self.host.as_ref(), &name)
            .await
            .map_err(speech_error)
    }

    /// The outcome model the person has chosen (what a write-up and Ask use), if any.
    pub async fn builtin_chosen_model(&self) -> Option<String> {
        sqlx::query_scalar::<_, String>("SELECT model FROM settings WHERE id = '1' AND provider = 'builtin-ai'")
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
            .filter(|m| !m.is_empty())
    }

    /// Chooses the outcome model, which must be on this phone and whole. Only this choice changes.
    pub async fn builtin_choose_model(&self, name: String) -> Result<(), SkjaldError> {
        let manager = self.builtin_manager().await?;
        if !manager.is_model_ready(&name, true).await {
            return Err(SkjaldError::from_display("That model is not on this phone yet."));
        }
        sqlx::query(
            r#"INSERT INTO settings (id, provider, model, whisperModel, ollamaEndpoint)
               VALUES ('1', 'builtin-ai', $1, 'large-v3', NULL)
               ON CONFLICT(id) DO UPDATE SET provider = 'builtin-ai', model = excluded.model"#,
        )
        .bind(&name)
        .execute(&self.pool)
        .await
        .map_err(SkjaldError::from_display)?;
        skjald_core::diag::note("models", &format!("outcome model chosen: {name}"));
        Ok(())
    }

    /// Stops a running outcome-model download (keeps the partial file).
    pub async fn cancel_builtin_download(&self, name: String) -> Result<(), SkjaldError> {
        self.builtin_manager().await?.cancel_download(&name).await.map_err(SkjaldError::from_display)
    }

    pub async fn delete_builtin_model(&self, name: String) -> Result<(), SkjaldError> {
        self.builtin_manager().await?.delete_model(&name).await.map_err(SkjaldError::from_display)
    }
}

/// One manager for the process: it holds the active-download and cancellation state.
static BUILTIN_MANAGER: OnceCell<Arc<ModelManager>> = OnceCell::const_new();

impl SkjaldCore {
    async fn builtin_manager(&self) -> Result<Arc<ModelManager>, SkjaldError> {
        BUILTIN_MANAGER
            .get_or_try_init(|| async {
                ob::builtin_ai::open_manager(self.host.as_ref()).await.map(Arc::new)
            })
            .await
            .cloned()
            .map_err(SkjaldError::from_display)
    }
}

// --- Background model downloads ---------------------------------------------------------------

/// The host's own download service for model files. On iOS this is a background `URLSession`, so a model keeps
/// downloading with the phone locked or the app left; `download` returns when the file is at `dest`, whole.
#[uniffi::export(with_foreign)]
#[async_trait::async_trait]
pub trait ModelFileDownloader: Send + Sync {
    async fn download(&self, key: String, url: String, dest: String, expected_bytes: u64) -> Result<(), SkjaldError>;
    /// Bytes received so far by the transfer `key`.
    fn received(&self, key: String) -> u64;
    fn cancel(&self, key: String);
}

struct ForeignDownloader(std::sync::Arc<dyn ModelFileDownloader>);

#[async_trait::async_trait]
impl skjald_core::native_download::FileDownloader for ForeignDownloader {
    async fn download(&self, key: String, url: String, dest: String, expected_bytes: u64) -> Result<(), String> {
        self.0.download(key, url, dest, expected_bytes).await.map_err(|e| e.to_string())
    }
    fn received(&self, key: String) -> u64 {
        self.0.received(key)
    }
    fn cancel(&self, key: String) {
        self.0.cancel(key)
    }
}

/// Registers (or, with `None`, removes) the host's model downloader. Call once at launch, before any download.
#[uniffi::export]
pub fn model_set_file_downloader(downloader: Option<std::sync::Arc<dyn ModelFileDownloader>>) {
    skjald_core::native_download::set_downloader(
        downloader.map(|d| std::sync::Arc::new(ForeignDownloader(d)) as std::sync::Arc<dyn skjald_core::native_download::FileDownloader>),
    );
}
