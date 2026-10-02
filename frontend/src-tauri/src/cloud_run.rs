//! Running a meeting's audio through Skjald Cloud and storing what comes back:
//! `skjald_core::cloud::run` (shared with the native app). This file keeps the Tauri commands and
//! the `AppHandle` form of `store_outcome`.

use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

use crate::state::AppState;

pub use skjald_core::cloud::run::*;

/// [`skjald_core::cloud::run::store_outcome`] with this app's hooks (tag rule, "outcome ready").
pub async fn store_outcome<R: Runtime>(app: &AppHandle<R>, pool: &SqlitePool, meeting_id: &str, outcome: &serde_json::Value) -> Result<(), String> {
    skjald_core::cloud::run::store_outcome(&crate::summary::env::outcome_env(app), pool, meeting_id, outcome).await
}

// --- Commands -------------------------------------------------------------------------

/// Stores the service URL and token. Choosing Cloud in Settings › Process on still decides
/// whether anything is sent; this only says where.
#[tauri::command]
pub async fn api_set_cloud_connection(state: State<'_, AppState>, url: String, token: String) -> Result<(), String> {
    set_static_connection(state.db_manager.pool(), &url, &token).await
}

/// Forgets the connection; Cloud then resolves to Device again.
#[tauri::command]
pub async fn api_clear_cloud_connection(state: State<'_, AppState>) -> Result<(), String> {
    clear_connection(state.db_manager.pool()).await
}

