//! Where you record: which country's rule and announcement language apply.
//!
//! The rule table, the region storage and the announce switch live in
//! `skjald_core::settings::consent` (shared with the native app); this file is the Tauri commands.

use tauri::State;

pub use skjald_core::settings::consent::*;

use crate::state::AppState;

/// `{ region, strict, language, source: "user" | "detected" }`. With nothing stored
/// the region is a best guess from the OS locale (`detected`), else `DK`; the
/// frontend may replace it with its own detection.
#[tauri::command]
pub async fn api_get_consent_settings(state: State<'_, AppState>) -> Result<ConsentSettings, String> {
    Ok(load_settings(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_get_announce_before_recording(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(load_announce(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_set_announce_before_recording(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    store_announce(state.db_manager.pool(), enabled).await
}

#[tauri::command]
pub async fn api_set_consent_settings(
    state: State<'_, AppState>,
    region: String,
) -> Result<ConsentSettings, String> {
    store_region(state.db_manager.pool(), &region).await
}
