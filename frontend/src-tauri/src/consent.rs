//! Where you record: which country's rule and announcement language apply.
//!
//! Settings > Recording > "Where you record" sets both the rule (must everyone
//! agree before anything is kept?) and the language of the announcement the
//! recording screen shows. The country is stored in `app_settings` under
//! `consent.region`; the rule and language follow from it through [`RULES`].
//!
//! OPEN QUESTION (design handoff): does consent *block* everywhere, or only where
//! the law requires it? Today only `strict` regions hold a recording back. That
//! decision is data: flip `strict` on a row of [`RULES`] (or add a row) and every
//! caller - the settings command, the frontend gate, the export - follows.

use sqlx::SqlitePool;
use tauri::State;

use crate::state::AppState;

// The rules and settings logic moved to `skjald-core` (shared with the native app).
pub use skjald_core::recording::consent::{
    load_announce, load_settings, normalize_region, parse_announce, region_from_locale, rule_for,
    store_region, ConsentSettings, Rule, ANNOUNCE_KEY, DEFAULT_REGION, FALLBACK, RULES,
};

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
    skjald_core::recording::consent::store_announce(state.db_manager.pool(), enabled).await
}

#[tauri::command]
pub async fn api_set_consent_settings(
    state: State<'_, AppState>,
    region: String,
) -> Result<ConsentSettings, String> {
    store_region(state.db_manager.pool(), &region).await
}
