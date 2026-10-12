//! Export a session as a file (PDF, Word, Markdown) or an email recap. The document building
//! lives in `skjald-core` (`sharing::export`) so the native app shares it; this file keeps the
//! Tauri commands and the parts that need an `AppHandle` (where exports are staged, and handing
//! the files to the user).

use crate::state::AppState;
pub use skjald_core::sharing::export::*;
use tauri::{AppHandle, Manager, Runtime, State};

/// Where exports are staged: the app's cache.
fn exports_dir<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    Ok(app.path().app_cache_dir().map_err(|e| e.to_string())?.join("exports"))
}

/// Removes staged exports older than `max_age` (see `skjald_core::sharing::export::clear_old_exports`).
pub fn clear_old_staged_exports<R: Runtime>(app: &AppHandle<R>, max_age: std::time::Duration) {
    if let Ok(dir) = exports_dir(app) {
        skjald_core::sharing::export::clear_old_exports(&dir, max_age);
    }
}

#[tauri::command]
pub async fn api_export_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    format: String,
    include: Include,
) -> Result<Vec<String>, String> {
    let dir = exports_dir(&app)?;
    skjald_core::sharing::export::export_session(state.db_manager.pool(), &dir, &meeting_id, &format, include).await
}

/// The email recap as a `mailto:` link (opens a draft; nothing is sent).
#[tauri::command]
pub async fn api_export_email(state: State<'_, AppState>, meeting_id: String) -> Result<String, String> {
    skjald_core::sharing::export::export_email(state.db_manager.pool(), &meeting_id).await
}

/// Hands exported files to the user: the share sheet on iOS (Save to Files,
/// Mail, AirDrop…), the Downloads folder elsewhere. Returns where files were
/// saved (empty on iOS, where the user chooses).
#[tauri::command]
pub async fn export_deliver<R: Runtime>(app: AppHandle<R>, files: Vec<String>) -> Result<Vec<String>, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_recording_session::RecordingSessionExt;
        app.recording_session().share_files(files).map_err(|e| e.to_string())?;
        return Ok(vec![]);
    }
    #[cfg(not(target_os = "ios"))]
    {
        use std::path::PathBuf;
        let downloads: PathBuf = app.path().download_dir().map_err(|e| e.to_string())?;
        let mut saved = vec![];
        for file in files {
            let src = PathBuf::from(&file);
            let name = src.file_name().ok_or("Bad file name")?.to_owned();
            let mut dest = downloads.join(&name);
            let mut n = 2;
            while dest.exists() {
                let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let ext = src.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                dest = downloads.join(format!("{} {}{}", stem, n, ext));
                n += 1;
            }
            std::fs::copy(&src, &dest).map_err(|e| e.to_string())?;
            saved.push(dest.to_string_lossy().to_string());
        }
        Ok(saved)
    }
}
