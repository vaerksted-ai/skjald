//! Settings > "Process on": Device or Cloud. The preference, the "what actually happens" resolution
//! and the client contract live in `skjald_core::cloud::processing` (shared with the native app);
//! this file keeps the Tauri commands.

use tauri::State;

use crate::state::AppState;

pub use skjald_core::cloud::processing::*;

#[tauri::command]
pub async fn api_get_process_on(state: State<'_, AppState>) -> Result<ProcessOnSetting, String> {
    Ok(current(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_set_process_on(state: State<'_, AppState>, mode: ProcessOn) -> Result<ProcessOnSetting, String> {
    set(state.db_manager.pool(), mode).await
}
