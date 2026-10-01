use tauri::{AppHandle, Manager, Runtime};

use crate::database::models::DictionaryEntry;
use crate::database::repositories::dictionary::DictionaryRepository;
use crate::state::AppState;

/// Resolves the shared SQLite pool from app state, or a user-facing error string if the
/// database hasn't been initialized yet.
fn pool_from_app<R: Runtime>(app: &AppHandle<R>) -> Result<sqlx::SqlitePool, String> {
    app.try_state::<AppState>()
        .map(|s| s.db_manager.pool().clone())
        .ok_or_else(|| "Database not initialized".to_string())
}

/// Lists every learned vocabulary term for the dictionary management page.
#[tauri::command]
pub async fn list_dictionary_terms<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<DictionaryEntry>, String> {
    let pool = pool_from_app(&app)?;
    DictionaryRepository::list_all(&pool)
        .await
        .map_err(|e| e.to_string())
}

/// Renames a learned term (e.g. correcting a bad auto-detected correction).
#[tauri::command]
pub async fn update_dictionary_term<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    new_term: String,
) -> Result<(), String> {
    let pool = pool_from_app(&app)?;
    DictionaryRepository::update_term(&pool, &id, &new_term)
        .await
        .map_err(|e| e.to_string())
}

/// Deletes a learned term outright.
#[tauri::command]
pub async fn delete_dictionary_term<R: Runtime>(app: AppHandle<R>, id: String) -> Result<(), String> {
    let pool = pool_from_app(&app)?;
    DictionaryRepository::delete(&pool, &id)
        .await
        .map_err(|e| e.to_string())
}

/// Adds a word or name to the vocabulary by hand. Trims it, refuses an empty or over-long
/// one (80 characters), and returns the existing entry when the word is already there in
/// any casing.
#[tauri::command]
pub async fn api_create_dictionary_term<R: Runtime>(
    app: AppHandle<R>,
    term: String,
) -> Result<DictionaryEntry, String> {
    let pool = pool_from_app(&app)?;
    DictionaryRepository::create_term(&pool, &term)
        .await
        .map_err(|e| e.to_string())
}

/// What the engine heard on a line it was unsure of, and up to three words it may have
/// meant (`{ heard, options }`). Found on this device without a model, from the
/// vocabulary, the people, tags and titles, and the same session's own words. `heard` is
/// null when the line has no uncertain word; `options` may be empty.
#[tauri::command]
pub async fn api_line_suggestions<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    line_id: String,
) -> Result<super::suggest::LineSuggestions, String> {
    let pool = pool_from_app(&app)?;
    super::suggest::for_line(&pool, &meeting_id, &line_id)
        .await
        .map_err(|e| format!("Failed to look for alternatives: {}", e))
}
