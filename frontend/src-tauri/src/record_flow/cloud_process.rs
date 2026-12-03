//! A recording made in cloud mode is recorded only (nothing is transcribed while it runs). After
//! Stop its audio goes to Skjald Cloud, and what comes back is stored exactly as the device's own
//! transcriber and outcome writer would have stored it, with the same events.
//!
//! The whole job (upload, wait, store, resume, cancel, the pending-job table) lives in
//! `skjald_core::cloud::jobs`, shared with the native app. This file turns an `AppHandle` into the
//! core's `JobEnv`, and keeps the Tauri commands.

use crate::state::AppState;
use skjald_core::cloud::jobs as core_jobs;
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager, Runtime, State};

pub use skjald_core::cloud::jobs::pending as jobs;
pub use skjald_core::cloud::jobs::*;

/// What the Tauri app adds to a cloud job: the "transcription completed" webhook.
pub struct TauriJobHooks;

impl core_jobs::JobHooks for TauriJobHooks {
    fn transcription_completed<'a>(
        &'a self,
        pool: &'a SqlitePool,
        meeting_id: &'a str,
    ) -> futures_util::future::BoxFuture<'a, ()> {
        Box::pin(async move {
            // Diarization is part of "the transcription" to an integration: it is done now (deduped per meeting). Without
            // speakers it is not: the Mac finds them next and sends the webhook then (`audio::retranscription::settle_cloud_meeting`).
            if core_jobs::meeting_has_speakers(pool, meeting_id).await {
                crate::webhooks::dispatcher::dispatch_transcription_completed_webhook(pool, meeting_id, "completed").await;
            }
        })
    }
}

/// Registers [`TauriJobHooks`] and the language preference with the core. Call once at setup.
pub fn install() {
    core_jobs::set_job_hooks(Some(std::sync::Arc::new(TauriJobHooks)));
    skjald_core::cloud::seams::set_language_preference(Some(std::sync::Arc::new(crate::get_language_preference_internal)));
}

fn job_env<R: Runtime>(app: &AppHandle<R>) -> core_jobs::JobEnv {
    core_jobs::JobEnv::new(crate::summary::env::outcome_env(app))
}

fn pool_of<R: Runtime>(app: &AppHandle<R>) -> Result<SqlitePool, String> {
    let state = app.try_state::<AppState>().ok_or_else(|| "App state not available".to_string())?;
    Ok(state.db_manager.pool().clone())
}

/// Starts the cloud job for a saved meeting in the background. See `skjald_core::cloud::jobs::start_job`.
pub async fn start_job<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    summary_language: Option<String>,
    language: Option<String>,
) -> Result<bool, String> {
    core_jobs::start_job(&job_env(app), &pool_of(app)?, meeting_id, summary_language, language).await
}

/// Settles every pending job. Called at launch, when the app returns to the front, and after an
/// iPhone upload finished while the app was away. Safe to call often.
pub async fn resume_pending<R: Runtime>(app: &AppHandle<R>) -> ResumeReport {
    match pool_of(app) {
        Ok(pool) => core_jobs::resume_pending(&job_env(app), &pool).await,
        Err(_) => ResumeReport::default(),
    }
}

/// "Write it up again" in cloud mode.
pub async fn rewrite_outcome<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, summary_language: Option<String>) -> Result<bool, String> {
    core_jobs::rewrite_outcome(&job_env(app), &pool_of(app)?, meeting_id, summary_language, None).await
}

// --- Commands -------------------------------------------------------------------------

/// Stops the cloud job of a meeting: its upload, the service's work (`DELETE /v1/jobs/{id}`), and
/// leaves the meeting with the reason "Cancelled". The audio stays on the device.
#[tauri::command]
pub async fn api_cloud_cancel_job<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    core_jobs::cancel_job(&job_env(&app), state.db_manager.pool(), &meeting_id).await
}

/// Settles the jobs the service holds for this device. The frontend calls it when the app comes
/// to the front; it also runs at launch.
#[tauri::command]
pub async fn api_cloud_resume_pending<R: Runtime>(app: AppHandle<R>) -> Result<ResumeReport, String> {
    Ok(resume_pending(&app).await)
}
