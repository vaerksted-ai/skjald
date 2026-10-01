//! Whether Skjald remembers voices, and forgetting them.
//!
//! Naming a voice keeps a voice print (a speaker embedding) on the device, and later meetings use it
//! to recognise that person. This is biometric-style data, so it has a switch and a way to delete
//! every voice print at once. Names stay: the lines of past meetings keep who said them.

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

use crate::state::AppState;

const REMEMBER_VOICES_KEY: &str = "remember_voices";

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

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ForgetReport {
    /// How many voices had a voice print (a stored voice or any sample of one).
    pub voice_prints_deleted: usize,
}

/// Deletes every voice print: all samples, and the averaged print on each voice (the owner's too).
/// Names and every line already transcribed stay.
pub async fn forget_all_voice_prints(pool: &SqlitePool) -> Result<ForgetReport, sqlx::Error> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM speakers
          WHERE voiceprint IS NOT NULL OR id IN (SELECT speaker_id FROM speaker_embeddings)",
    )
    .fetch_one(pool)
    .await?;
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM speaker_embeddings").execute(&mut *tx).await?;
    sqlx::query("UPDATE speakers SET voiceprint = NULL, embedding_model = NULL WHERE voiceprint IS NOT NULL OR embedding_model IS NOT NULL")
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(ForgetReport { voice_prints_deleted: n as usize })
}

#[tauri::command]
pub async fn forget_voice_prints(state: State<'_, AppState>) -> Result<ForgetReport, String> {
    forget_all_voice_prints(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to forget the voice prints: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn speaker(pool: &SqlitePool, id: &str, name: &str, print: bool) {
        let sql = if print {
            "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at) VALUES (?, ?, x'0102', 'm', 'now', 'now')"
        } else {
            "INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, 'now', 'now')"
        };
        sqlx::query(sql).bind(id).bind(name).execute(pool).await.unwrap();
    }

    #[tokio::test]
    async fn forgets_prints_and_samples_but_keeps_names() {
        let pool = test_pool().await;
        speaker(&pool, "sp-1", "Mette", true).await;
        speaker(&pool, "sp-2", "Jonas", true).await;
        speaker(&pool, "sp-3", "Speaker 3", false).await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', 'now', 'now')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES ('e1', 'sp-1', 'm1', x'01', 'm', 'now')")
            .execute(&pool)
            .await
            .unwrap();
        // A sample for a voice that has no averaged print yet still counts.
        sqlx::query("INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES ('e2', 'sp-3', 'm1', x'01', 'm', 'now')")
            .execute(&pool)
            .await
            .unwrap();

        let report = forget_all_voice_prints(&pool).await.unwrap();
        assert_eq!(report, ForgetReport { voice_prints_deleted: 3 });

        let (samples,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings").fetch_one(&pool).await.unwrap();
        let (prints,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL").fetch_one(&pool).await.unwrap();
        let (named,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE display_name IN ('Mette', 'Jonas')").fetch_one(&pool).await.unwrap();
        assert_eq!((samples, prints, named), (0, 0, 2));
    }

    #[tokio::test]
    async fn forgetting_with_nothing_stored_is_a_clean_no_op() {
        let pool = test_pool().await;
        assert_eq!(forget_all_voice_prints(&pool).await.unwrap(), ForgetReport { voice_prints_deleted: 0 });
    }
}
