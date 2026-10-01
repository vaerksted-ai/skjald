//! "Delete everything" (Settings > Privacy): the Tauri command. The wipe is
//! `skjald_core::settings::privacy::wipe`.

pub use skjald_core::settings::privacy::wipe::*;

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
struct WipeProgress {
    done: usize,
    total: usize,
}

/// Emits `wipe-progress { done, total }` while it works. Needs the exact phrase, checked here,
/// and refuses while a recording is running.
#[tauri::command]
pub async fn api_delete_everything<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    state: tauri::State<'_, crate::state::AppState>,
    confirmation: String,
) -> Result<WipeReport, String> {
    use tauri::Emitter;
    if !phrase_matches(&confirmation) {
        return Err(format!("Type \"{}\" to confirm.", CONFIRM_PHRASE));
    }
    if crate::audio::recording_commands::is_recording().await {
        return Err("Stop the recording first.".to_string());
    }
    let pool = state.db_manager.pool().clone();
    let roots = crate::retention::recordings_roots(&app).await;
    let emitter = app.clone();
    wipe(&pool, &roots, move |done, total| {
        let _ = emitter.emit("wipe-progress", WipeProgress { done, total });
    })
    .await
}
