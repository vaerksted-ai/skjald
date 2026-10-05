//! Keep & delete: Skjald forgets on a schedule the user sets.
//!
//! The schedule, the sweep and the storage numbers live in `skjald_core::settings::retention`
//! (shared with the native app). This file keeps what needs Tauri: where the recordings folders are,
//! the daily timer, and the commands.

use crate::state::AppState;
use chrono::Utc;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime, State};

pub use skjald_core::settings::retention::*;
pub(crate) use skjald_core::settings::kv::{get_setting, set_setting};

/// The recordings folders Skjald manages: the default one and the one set in
/// Settings. File deletions are confined to session folders inside these.
pub(crate) async fn recordings_roots<R: Runtime>(app: &AppHandle<R>) -> Vec<PathBuf> {
    let app_data_dir = app.path().app_data_dir().ok();
    let mut roots = vec![crate::audio::recording_preferences::get_default_recordings_folder(app_data_dir.as_deref())];
    if let Ok(prefs) = crate::audio::recording_preferences::load_recording_preferences(app).await {
        roots.push(prefs.save_folder);
    }
    roots
}

/// Runs the sweep now and then once a day while the app runs.
pub fn start_daily_sweep<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            // The database is managed only after onboarding; until then, check back soon.
            let Some(state) = app.try_state::<AppState>() else {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                continue;
            };
            let roots = recordings_roots(&app).await;
            match sweep(state.db_manager.pool(), Utc::now(), &roots).await {
                Ok(r) if r != SweepReport::default() => log::info!("retention: {:?}", r),
                Ok(_) => {}
                Err(e) => log::error!("retention: sweep failed: {}", e),
            }
            // Exported files are copies of sessions; do not let them outlive the schedule.
            crate::export::clear_old_staged_exports(&app, std::time::Duration::from_secs(60 * 60));
            tokio::time::sleep(std::time::Duration::from_secs(24 * 60 * 60)).await;
        }
    });
}

#[tauri::command]
pub async fn api_get_retention(state: State<'_, AppState>) -> Result<RetentionView, String> {
    view(state.db_manager.pool()).await.map_err(|e| format!("Failed to load retention: {}", e))
}

#[tauri::command]
pub async fn api_set_retention<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    audio: Option<String>,
    text: Option<String>,
    delete_audio_after_outcome: Option<bool>,
) -> Result<RetentionView, String> {
    let roots = recordings_roots(&app).await;
    set_retention(state.db_manager.pool(), &roots, audio, text, delete_audio_after_outcome).await
}

#[tauri::command]
pub async fn api_preview_retention(
    state: State<'_, AppState>,
    audio: Option<String>,
    text: Option<String>,
) -> Result<RetentionImpact, String> {
    preview_retention(state.db_manager.pool(), audio, text).await
}

#[tauri::command]
pub async fn api_set_hold(state: State<'_, AppState>, meeting_id: String, held: bool) -> Result<(), String> {
    set_hold(state.db_manager.pool(), &meeting_id, held).await
}

#[tauri::command]
pub async fn api_get_storage(state: State<'_, AppState>) -> Result<StorageView, String> {
    storage(state.db_manager.pool()).await
}

/// "Free up": deletes every recording except held ones; keeps all text.
#[tauri::command]
pub async fn api_free_up_audio<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<usize, String> {
    let roots = recordings_roots(&app).await;
    free_up_audio(state.db_manager.pool(), &roots).await
}
