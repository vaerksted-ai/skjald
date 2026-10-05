//! Whether Skjald remembers voices, and forgetting them.
//!
//! The switch's storage and the forgetting live in `skjald_core::settings` (shared with the native
//! app); this file is the Tauri commands, which find the preferences file through the store plugin.

use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

pub use skjald_core::settings::voices::{forget_all_voice_prints, ForgetReport};

use crate::state::AppState;

const REMEMBER_VOICES_KEY: &str = skjald_core::settings::store::REMEMBER_VOICES_KEY;

/// Whether new voice prints are stored and old ones matched. On by default: naming a voice has
/// always been remembered; the person can turn it off in Settings › Privacy.
pub fn remember_voices<R: Runtime>(app: &AppHandle<R>) -> bool {
    use tauri_plugin_store::StoreExt;
    app.store("app_preferences.json")
        .ok()
        .and_then(|store| store.get(REMEMBER_VOICES_KEY))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

fn set_remember<R: Runtime>(app: &AppHandle<R>, on: bool) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;
    let store = app.store("app_preferences.json").map_err(|e| e.to_string())?;
    store.set(REMEMBER_VOICES_KEY, serde_json::Value::Bool(on));
    store.save().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_remember_voices<R: Runtime>(app: AppHandle<R>) -> Result<bool, String> {
    Ok(remember_voices(&app))
}

/// Turning it off stops new voice prints and matching; the ones already kept stay until the person
/// forgets them (`forget_voice_prints`).
#[tauri::command]
pub async fn set_remember_voices<R: Runtime>(app: AppHandle<R>, enabled: bool) -> Result<(), String> {
    set_remember(&app, enabled)
}

#[tauri::command]
pub async fn forget_voice_prints(state: State<'_, AppState>) -> Result<ForgetReport, String> {
    let pool: &SqlitePool = state.db_manager.pool();
    forget_all_voice_prints(pool)
        .await
        .map_err(|e| format!("Failed to forget the voice prints: {}", e))
}
