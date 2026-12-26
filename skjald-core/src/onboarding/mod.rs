//! Onboarding and models: first-launch status, model recommendation and download.
//!
//! Owned by the "onboarding" feature. Moved out of the Tauri crate:
//! - this file: the onboarding status record, its on-disk form and the choices saved when
//!   onboarding completes (Tauri's `onboarding.rs`);
//! - `config`: model defaults, the Whisper catalogue and the by-RAM engine recommendation
//!   (Tauri's `config.rs`);
//! - `speech`: Whisper and Parakeet model listing, download, cancel, validate, delete (the model
//!   management half of the Tauri `whisper_engine` and `parakeet_engine`; inference is not here);
//! - `builtin_ai`: the on-device outcome model's catalogue and manager (Tauri's
//!   `summary::summary_engine::models` and `model_manager`).

pub mod builtin_ai;
pub mod config;
pub mod device_class;
pub mod speech;

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// The file the desktop app's store plugin writes the status to, under the app data directory.
/// The core reads and writes the same file in the same shape (`{"status": {...}}`).
pub const STATUS_FILE: &str = "onboarding-status.json";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OnboardingStatus {
    pub version: String,
    pub completed: bool,
    pub current_step: u8,
    pub model_status: ModelStatus,
    /// Where the person chose, on the first-run "Where should Skjald do the work?" screen, to have
    /// the work done: `FIRST_RUN_PHONE` or `FIRST_RUN_CLOUD_ONLY`. `None` until Continue was pressed
    /// there, so a relaunch on that screen shows it again with nothing selected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_run_choice: Option<String>,
    pub last_updated: String,
}

/// The first-run choice: models on this device, downloaded in the background.
pub const FIRST_RUN_PHONE: &str = "phone";
/// The first-run choice: no download; write-ups happen in Skjald Cloud once there is a plan.
pub const FIRST_RUN_CLOUD_ONLY: &str = "cloud_only";

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ModelStatus {
    // Download status of the selected transcription engine (Parakeet or Whisper); the field
    // name predates per-engine selection and is kept for on-disk backward-compatibility. See
    // `selected_transcript_provider` for which engine this status refers to.
    pub parakeet: String, // "downloaded" | "not_downloaded" | "downloading"
    pub summary: String, // Generic field for summary model (Qwen 3.5 or legacy Gemma variants)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_summary_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_transcript_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_transcript_model: Option<String>,
}

impl Default for OnboardingStatus {
    fn default() -> Self {
        Self {
            version: "1.0".to_string(),
            completed: false,
            current_step: 1,
            model_status: ModelStatus {
                parakeet: "not_downloaded".to_string(),
                summary: "not_downloaded".to_string(),
                selected_summary_model: None,
                selected_transcript_provider: None,
                selected_transcript_model: None,
            },
            first_run_choice: None,
            last_updated: chrono::Utc::now().to_rfc3339(),
        }
    }
}

// --- Persistence ----------------------------------------------------------------------------

fn status_path(data_dir: &Path) -> PathBuf {
    data_dir.join(STATUS_FILE)
}

/// The saved status, or `None` if onboarding has never been saved. An unreadable file counts as
/// never saved, as the desktop app treats it.
pub fn load_status(data_dir: &Path) -> Option<OnboardingStatus> {
    let text = std::fs::read_to_string(status_path(data_dir)).ok()?;
    let root: serde_json::Value = serde_json::from_str(&text).ok()?;
    serde_json::from_value(root.get("status")?.clone()).ok()
}

/// Saves the status (stamping `last_updated`), keeping any other keys the file holds.
pub fn save_status(data_dir: &Path, status: &OnboardingStatus) -> Result<()> {
    let path = status_path(data_dir);
    let mut root: serde_json::Map<String, serde_json::Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut status = status.clone();
    status.last_updated = chrono::Utc::now().to_rfc3339();
    root.insert("status".to_string(), serde_json::to_value(&status)?);
    write_atomically(&path, &serde_json::to_vec_pretty(&root)?)
}

/// Forgets the saved status, so the next launch starts onboarding again.
pub fn reset_status(data_dir: &Path) -> Result<()> {
    let path = status_path(data_dir);
    let Some(mut root) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&t).ok())
    else {
        return Ok(());
    };
    root.remove("status");
    write_atomically(&path, &serde_json::to_vec_pretty(&root)?)
}

/// Records the first-run choice (`FIRST_RUN_PHONE` or `FIRST_RUN_CLOUD_ONLY`) in the status, keeping
/// the rest of it; the status is created if it was never saved. Anything else is refused.
///
/// The choice is its own setting on purpose: the process-on preference only knows Device and Cloud
/// and refuses Cloud until a service is connected, which a person who just chose "Cloud only" does
/// not have yet.
pub fn set_first_run_choice(data_dir: &Path, choice: &str) -> Result<()> {
    if choice != FIRST_RUN_PHONE && choice != FIRST_RUN_CLOUD_ONLY {
        return Err(anyhow!("Unknown first-run choice: {choice}"));
    }
    let mut status = load_status(data_dir).unwrap_or_default();
    status.first_run_choice = Some(choice.to_string());
    save_status(data_dir, &status)
}

/// [`set_first_run_choice`], and the write-ups mode that goes with it, so "Cloud only" is never a choice with no
/// way to process anything: `FIRST_RUN_CLOUD_ONLY` stores the mode "cloud_only" (a recording then waits on the
/// device and the app opens the plan sheet at the first Done), and the choice is also stored where
/// `cloud::processing::default_mode` reads it. `FIRST_RUN_PHONE` puts the mode back to Device only if Cloud only was stored
/// (a person who runs first run again); any other mode they chose in Settings is left alone.
pub async fn apply_first_run_choice(pool: &SqlitePool, data_dir: &Path, choice: &str) -> Result<()> {
    use crate::cloud::processing::{ProcessOn, FIRST_RUN_CHOICE_KEY, PROCESS_ON_KEY};
    use crate::settings::kv::{get_setting, set_setting};
    set_first_run_choice(data_dir, choice)?;
    set_setting(pool, FIRST_RUN_CHOICE_KEY, choice).await.map_err(|e| anyhow!("Failed to save the first-run choice: {e}"))?;
    if choice == FIRST_RUN_CLOUD_ONLY {
        set_setting(pool, PROCESS_ON_KEY, ProcessOn::CloudOnly.as_str())
            .await
            .map_err(|e| anyhow!("Failed to save where processing happens: {e}"))?;
    } else if get_setting(pool, PROCESS_ON_KEY).await.as_deref().and_then(ProcessOn::from_word) == Some(ProcessOn::CloudOnly) {
        set_setting(pool, PROCESS_ON_KEY, ProcessOn::Device.as_str())
            .await
            .map_err(|e| anyhow!("Failed to save where processing happens: {e}"))?;
    }
    Ok(())
}

/// The saved first-run choice, or `None` while it has not been made.
pub fn first_run_choice(data_dir: &Path) -> Option<String> {
    load_status(data_dir).and_then(|s| s.first_run_choice)
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes).map_err(|e| anyhow!("Failed to write onboarding status: {e}"))?;
    std::fs::rename(&tmp, path).map_err(|e| anyhow!("Failed to save onboarding status: {e}"))?;
    Ok(())
}

/// Whether the app should show onboarding: it has not been completed.
pub fn needs_onboarding(data_dir: &Path) -> bool {
    !load_status(data_dir).map(|s| s.completed).unwrap_or(false)
}

// --- Completing -----------------------------------------------------------------------------

/// The step number a finished onboarding records (the last of the old six).
pub const COMPLETED_STEP: u8 = 6;

/// What `complete_onboarding` settled on after filling in defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletedChoices {
    pub summary_model: Option<String>,
    pub transcript_provider: String,
    pub transcript_model: String,
}

/// Saves the person's model choices to the database, before onboarding is marked complete:
/// the outcome model (provider `builtin-ai`; `None` means set up later in Settings) and the
/// transcription engine (falling back to `fallback_engine`, the system recommendation, when the
/// caller passed no choice).
pub async fn save_model_choices(
    pool: &SqlitePool,
    summary_model: Option<&str>,
    transcript_provider: Option<&str>,
    transcript_model: Option<&str>,
    fallback_engine: (&str, &str),
) -> Result<CompletedChoices, sqlx::Error> {
    if let Some(model) = summary_model {
        sqlx::query(
            r#"
            INSERT INTO settings (id, provider, model, whisperModel, ollamaEndpoint)
            VALUES ('1', $1, $2, $3, $4)
            ON CONFLICT(id) DO UPDATE SET
                provider = excluded.provider,
                model = excluded.model,
                whisperModel = excluded.whisperModel,
                ollamaEndpoint = excluded.ollamaEndpoint
            "#,
        )
        .bind("builtin-ai")
        .bind(model)
        .bind("large-v3")
        .bind(None::<&str>)
        .execute(pool)
        .await?;
    }

    let provider = transcript_provider.unwrap_or(fallback_engine.0).to_string();
    let model = transcript_model.unwrap_or(fallback_engine.1).to_string();
    sqlx::query(
        r#"
        INSERT INTO transcript_settings (id, provider, model)
        VALUES ('1', $1, $2)
        ON CONFLICT(id) DO UPDATE SET
            provider = excluded.provider,
            model = excluded.model
        "#,
    )
    .bind(&provider)
    .bind(&model)
    .execute(pool)
    .await?;

    Ok(CompletedChoices {
        summary_model: summary_model.map(str::to_string),
        transcript_provider: provider,
        transcript_model: model,
    })
}

/// Marks a status complete with the settled choices. Pure; the caller persists it.
pub fn apply_completion(status: &mut OnboardingStatus, choices: &CompletedChoices) {
    status.completed = true;
    status.current_step = COMPLETED_STEP;
    status.model_status.parakeet = "downloaded".to_string();
    status.model_status.summary =
        if choices.summary_model.is_some() { "downloaded" } else { "skipped" }.to_string();
    status.model_status.selected_summary_model = choices.summary_model.clone();
    status.model_status.selected_transcript_provider = Some(choices.transcript_provider.clone());
    status.model_status.selected_transcript_model = Some(choices.transcript_model.clone());
}

/// Saves the choices, then marks onboarding complete in the status file. The database is written
/// first so a failure there leaves onboarding incomplete.
pub async fn complete_onboarding(
    pool: &SqlitePool,
    data_dir: &Path,
    summary_model: Option<&str>,
    transcript_provider: Option<&str>,
    transcript_model: Option<&str>,
    fallback_engine: (&str, &str),
) -> Result<()> {
    let choices =
        save_model_choices(pool, summary_model, transcript_provider, transcript_model, fallback_engine)
            .await
            .map_err(|e| anyhow!("Failed to save model configuration: {e}"))?;
    let mut status = load_status(data_dir).unwrap_or_default();
    apply_completion(&mut status, &choices);
    save_status(data_dir, &status)
}

// --- Takes recorded before a model was on the device ---------------------------------------

/// Whether a take's stored failure means it only waits for a speech model: no engine was
/// registered when it was recorded (`recording::session::NO_ENGINE_DETAIL`), or Whisper found no
/// model file (`MODEL_NOT_ON_DEVICE`, `NO_MODEL_ON_DEVICE`). Any other failure
/// is a fault the Processing screen reports instead.
pub fn is_waiting_for_model(reason: &str) -> bool {
    reason.contains(crate::recording::session::NO_ENGINE_DETAIL)
        || reason.contains(MODEL_NOT_ON_DEVICE)
        || reason.contains(NO_MODEL_ON_DEVICE)
}

/// How Whisper says the named model is missing ("The speech model \"x\" is not on this device. ..."), and that
/// none is ("No speech model is on this device. ..."). `whisper::service::resolve_model` builds its errors from these.
pub const MODEL_NOT_ON_DEVICE: &str = "is not on this device. Download it in Settings.";
pub const NO_MODEL_ON_DEVICE: &str = "No speech model is on this device. Download one in Settings.";

/// The sessions whose transcript waits for a speech model, oldest first: recorded while no model
/// was on the device, with their audio still in place. The app transcribes them ("transcribe the
/// rest" from the start) and writes their outcome once the model arrives.
pub async fn sessions_waiting_for_model(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, transcription_error FROM meetings
         WHERE transcription_error IS NOT NULL AND transcription_error != ''
           AND folder_path IS NOT NULL AND folder_path != ''
         ORDER BY created_at ASC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().filter(|(_, reason)| is_waiting_for_model(reason)).map(|(id, _)| id).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_status_deserializes_without_selected_summary_model() {
        let status: OnboardingStatus = serde_json::from_str(
            r#"{
                "version": "1.0",
                "completed": true,
                "current_step": 4,
                "model_status": {
                    "parakeet": "downloaded",
                    "summary": "downloaded"
                },
                "last_updated": "2026-05-30T00:00:00Z"
            }"#,
        )
        .expect("old onboarding status should remain compatible");

        assert_eq!(status.model_status.selected_summary_model, None);
    }

    #[test]
    fn nothing_saved_means_onboarding_is_needed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_status(dir.path()).is_none());
        assert!(needs_onboarding(dir.path()));
    }

    #[test]
    fn status_round_trips_through_the_desktop_store_format() {
        let dir = tempfile::tempdir().unwrap();
        let mut status = OnboardingStatus::default();
        status.current_step = 2;
        save_status(dir.path(), &status).unwrap();

        // The store plugin's file: a JSON object with the status under "status".
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join(STATUS_FILE)).unwrap()).unwrap();
        assert_eq!(raw["status"]["current_step"], 2);

        let loaded = load_status(dir.path()).unwrap();
        assert_eq!(loaded.current_step, 2);
        assert!(!loaded.completed);
        assert!(needs_onboarding(dir.path()));
    }

    #[test]
    fn a_file_written_by_the_desktop_app_is_read() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(STATUS_FILE),
            r#"{"status":{"version":"1.0","completed":true,"current_step":6,
                "model_status":{"parakeet":"downloaded","summary":"skipped"},
                "last_updated":"2026-05-30T00:00:00Z"},"other":1}"#,
        )
        .unwrap();
        assert!(!needs_onboarding(dir.path()));
        // Saving keeps keys it does not own.
        save_status(dir.path(), &load_status(dir.path()).unwrap()).unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join(STATUS_FILE)).unwrap()).unwrap();
        assert_eq!(raw["other"], 1);
    }

    #[tokio::test]
    async fn choosing_cloud_only_stores_the_write_ups_mode_and_phone_undoes_only_that() {
        use crate::cloud::processing::{self, ProcessOn};
        use crate::settings::kv::set_setting;
        let pool = crate::test_support::test_pool().await;
        let dir = tempfile::tempdir().unwrap();

        apply_first_run_choice(&pool, dir.path(), FIRST_RUN_CLOUD_ONLY).await.unwrap();
        assert_eq!(first_run_choice(dir.path()).as_deref(), Some("cloud_only"));
        assert_eq!(processing::load(&pool).await, ProcessOn::CloudOnly);

        // First run again, this time on the phone: Cloud only goes back to Device.
        apply_first_run_choice(&pool, dir.path(), FIRST_RUN_PHONE).await.unwrap();
        assert_eq!(processing::load(&pool).await, ProcessOn::Device);

        // A mode chosen in Settings is not overwritten by the phone choice.
        set_setting(&pool, processing::PROCESS_ON_KEY, "cloud").await.unwrap();
        apply_first_run_choice(&pool, dir.path(), FIRST_RUN_PHONE).await.unwrap();
        assert_eq!(processing::load(&pool).await, ProcessOn::Cloud);

        // Garbage is refused and changes nothing.
        assert!(apply_first_run_choice(&pool, dir.path(), "laptop").await.is_err());
        assert_eq!(processing::load(&pool).await, ProcessOn::Cloud);
    }

    #[test]
    fn the_first_run_choice_is_kept_with_the_status_and_absent_until_made() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(first_run_choice(dir.path()), None);
        // Nothing saved yet: the choice creates the status, still incomplete.
        set_first_run_choice(dir.path(), FIRST_RUN_CLOUD_ONLY).unwrap();
        let status = load_status(dir.path()).unwrap();
        assert_eq!(status.first_run_choice.as_deref(), Some("cloud_only"));
        assert!(!status.completed);
        assert!(needs_onboarding(dir.path()));
        // Saving the status again (the step changed) keeps it.
        let mut status = status;
        status.current_step = 3;
        save_status(dir.path(), &status).unwrap();
        assert_eq!(first_run_choice(dir.path()).as_deref(), Some("cloud_only"));
        // It can be changed, not invented.
        set_first_run_choice(dir.path(), FIRST_RUN_PHONE).unwrap();
        assert_eq!(first_run_choice(dir.path()).as_deref(), Some("phone"));
        assert!(set_first_run_choice(dir.path(), "laptop").is_err());
        assert_eq!(first_run_choice(dir.path()).as_deref(), Some("phone"));
        // Not written to disk while unset: a file from before this field reads back as None.
        reset_status(dir.path()).unwrap();
        save_status(dir.path(), &OnboardingStatus::default()).unwrap();
        let raw = std::fs::read_to_string(dir.path().join(STATUS_FILE)).unwrap();
        assert!(!raw.contains("first_run_choice"));
        assert_eq!(first_run_choice(dir.path()), None);
    }

    #[test]
    fn a_take_waits_for_a_model_only_for_the_missing_model_failures() {
        assert!(is_waiting_for_model("The transcriber could not be started: There is no speech recognition engine in this build"));
        assert!(is_waiting_for_model(
            "The transcriber stopped with an error: The speech model \"small-q5_1\" is not on this device. Download it in Settings."
        ));
        assert!(is_waiting_for_model("The transcriber stopped with an error: No speech model is on this device. Download one in Settings."));
        assert!(!is_waiting_for_model("The transcriber stopped with an error: out of memory"));
        assert!(!is_waiting_for_model(crate::partial::DEFERRED_REASON));
        assert!(!is_waiting_for_model(""));
    }

    #[tokio::test]
    async fn sessions_waiting_for_a_model_are_the_ones_with_audio_and_a_missing_model_failure() {
        let pool = crate::test_support::test_pool().await;
        let rows = [
            ("waits", "/takes/a", Some("The transcriber could not be started: There is no speech recognition engine in this build"), "2026-10-02T10:00:00Z"),
            ("waits-too", "/takes/b", Some("The transcriber stopped with an error: The speech model \"x\" is not on this device. Download it in Settings."), "2026-10-01T10:00:00Z"),
            ("other-fault", "/takes/c", Some("The transcriber stopped with an error: out of memory"), "2026-10-01T11:00:00Z"),
            ("fine", "/takes/d", None, "2026-10-01T12:00:00Z"),
            ("no-audio", "", Some("There is no speech recognition engine in this build"), "2026-10-01T13:00:00Z"),
        ];
        for (id, folder, reason, created) in rows {
            sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path, transcription_error) VALUES (?, 'T', ?, ?, ?, ?)")
                .bind(id)
                .bind(created)
                .bind(created)
                .bind(if folder.is_empty() { None } else { Some(folder) })
                .bind(reason)
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(sessions_waiting_for_model(&pool).await.unwrap(), vec!["waits-too".to_string(), "waits".to_string()]);
    }

    #[test]
    fn reset_forgets_the_status() {
        let dir = tempfile::tempdir().unwrap();
        save_status(dir.path(), &OnboardingStatus::default()).unwrap();
        reset_status(dir.path()).unwrap();
        assert!(load_status(dir.path()).is_none());
        // Resetting with nothing saved is fine.
        reset_status(tempfile::tempdir().unwrap().path()).unwrap();
    }

    #[tokio::test]
    async fn completing_saves_choices_then_marks_complete() {
        let pool = crate::test_support::test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        complete_onboarding(&pool, dir.path(), Some("qwen3.5:2b"), None, None, ("localWhisper", "small-q5_1"))
            .await
            .unwrap();

        let status = load_status(dir.path()).unwrap();
        assert!(status.completed);
        assert_eq!(status.current_step, COMPLETED_STEP);
        assert_eq!(status.model_status.summary, "downloaded");
        assert_eq!(status.model_status.selected_summary_model.as_deref(), Some("qwen3.5:2b"));
        // No explicit engine: the fallback recommendation is recorded.
        assert_eq!(status.model_status.selected_transcript_provider.as_deref(), Some("localWhisper"));
        assert_eq!(status.model_status.selected_transcript_model.as_deref(), Some("small-q5_1"));

        let (provider, model): (String, String) =
            sqlx::query_as("SELECT provider, model FROM settings WHERE id = '1'").fetch_one(&pool).await.unwrap();
        assert_eq!((provider.as_str(), model.as_str()), ("builtin-ai", "qwen3.5:2b"));
        let (tp, tm): (String, String) =
            sqlx::query_as("SELECT provider, model FROM transcript_settings WHERE id = '1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((tp.as_str(), tm.as_str()), ("localWhisper", "small-q5_1"));
    }

    #[tokio::test]
    async fn skipping_the_outcome_model_is_recorded_and_touches_no_summary_settings() {
        let pool = crate::test_support::test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        complete_onboarding(&pool, dir.path(), None, Some("parakeet"), Some("parakeet-tdt-0.6b-v3-int8"), ("x", "y"))
            .await
            .unwrap();
        let status = load_status(dir.path()).unwrap();
        assert_eq!(status.model_status.summary, "skipped");
        assert_eq!(status.model_status.selected_summary_model, None);
        assert_eq!(status.model_status.selected_transcript_provider.as_deref(), Some("parakeet"));
    }
}
