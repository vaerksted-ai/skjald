//! "Delete everything" (Settings > Privacy). Removes every session and what
//! hangs off it, the vocabulary, the dictation history and the voices, then
//! compacts the database file so the deleted text does not linger in free pages.
//!
//! It reuses the two paths that already delete safely: a session's rows go the
//! way an erasure request removes them (`erasure::delete_session_rows`, one
//! transaction per session) and its folder goes the way retention removes it
//! (`retention::remove_session_files`, which never touches a path outside the
//! recordings folders).
//!
//! Nothing is skipped silently. A session on legal hold is kept (a hold survives
//! a wipe, as Settings says) and counted in the report; a folder that could not be
//! emptied is counted too. Settings, destinations, tags, calendar connections and
//! erasure receipts are not user content and stay: the dialog says so.

use super::erasure::{compact, delete_session_rows, RUNNING};
use crate::retention::{inside_roots, remove_session_files};
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

/// What the user types to confirm. Checked here, so a caller that skips the
/// dialog cannot skip the phrase.
pub const CONFIRM_PHRASE: &str = "delete everything";

/// The device owner's own voice; never deleted as "someone else's voice".
const ME_SPEAKER_ID: &str = crate::database::repositories::speaker::ME_SPEAKER_ID;

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WipeReport {
    pub sessions_deleted: usize,
    /// Sessions on legal hold, kept.
    pub sessions_held: usize,
    /// Session folders that are still on disk afterwards (outside the recordings
    /// folders, or holding files Skjald did not write).
    pub folders_left: usize,
    pub vocabulary_deleted: usize,
    pub dictations_deleted: usize,
    /// Voices removed (named or not), each with its voice print.
    pub voices_deleted: usize,
}

#[derive(Debug, Clone, Serialize)]
struct WipeProgress {
    done: usize,
    total: usize,
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    id: String,
    folder_path: Option<String>,
    held_at: Option<String>,
}

/// True when the typed text is the confirmation phrase (case and outer spaces do not matter).
pub fn phrase_matches(typed: &str) -> bool {
    typed.trim().eq_ignore_ascii_case(CONFIRM_PHRASE)
}

/// Deletes everything but held sessions. `progress(done, total)` is called before the first
/// session and after each one. Stops at the first database error; running it again finishes.
pub async fn wipe(
    pool: &SqlitePool,
    roots: &[PathBuf],
    progress: impl Fn(usize, usize),
) -> Result<WipeReport, String> {
    let _guard = RUNNING.lock().await;
    let db = |e: sqlx::Error| format!("Delete everything failed: {}", e);
    let mut report = WipeReport::default();
    let mut conn = pool.acquire().await.map_err(db)?;
    // Free pages of deleted rows are overwritten, not just unlinked.
    let _ = sqlx::query("PRAGMA secure_delete = ON").execute(&mut *conn).await;

    let rows: Vec<Row> = sqlx::query_as("SELECT id, folder_path, held_at FROM meetings")
        .fetch_all(&mut *conn)
        .await
        .map_err(db)?;
    let (held, targets): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| r.held_at.is_some());
    report.sessions_held = held.len();

    let total = targets.len();
    progress(0, total);
    for (i, row) in targets.iter().enumerate() {
        // Files first: once the row is gone nothing points at the folder any more.
        if let Some(folder) = row.folder_path.as_deref() {
            let folder = Path::new(folder);
            if inside_roots(folder, roots) {
                remove_session_files(folder, roots);
            }
            if folder.exists() {
                report.folders_left += 1;
            }
        }
        delete_session_rows(&mut conn, &row.id).await.map_err(db)?;
        report.sessions_deleted += 1;
        progress(i + 1, total);
    }

    report.dictations_deleted = sqlx::query("DELETE FROM dictations")
        .execute(&mut *conn)
        .await
        .map_err(db)?
        .rows_affected() as usize;
    report.vocabulary_deleted = sqlx::query("DELETE FROM dictionary")
        .execute(&mut *conn)
        .await
        .map_err(db)?
        .rows_affected() as usize;

    // Voices that no remaining (held) session uses go with their voice prints. The owner's own
    // voice stays as a row, but its voice print goes when nothing is held.
    sqlx::query(
        "DELETE FROM speaker_embeddings WHERE speaker_id IN (
            SELECT id FROM speakers WHERE id != ?1
              AND id NOT IN (SELECT speaker_id FROM transcripts WHERE speaker_id IS NOT NULL)
              AND id NOT IN (SELECT speaker_id FROM transcript_edits WHERE speaker_id IS NOT NULL))",
    )
    .bind(ME_SPEAKER_ID)
    .execute(&mut *conn)
    .await
    .map_err(db)?;
    report.voices_deleted = sqlx::query(
        "DELETE FROM speakers WHERE id != ?1
           AND id NOT IN (SELECT speaker_id FROM transcripts WHERE speaker_id IS NOT NULL)
           AND id NOT IN (SELECT speaker_id FROM transcript_edits WHERE speaker_id IS NOT NULL)",
    )
    .bind(ME_SPEAKER_ID)
    .execute(&mut *conn)
    .await
    .map_err(db)?
    .rows_affected() as usize;
    if report.sessions_held == 0 {
        sqlx::query("DELETE FROM speaker_embeddings WHERE speaker_id = ?")
            .bind(ME_SPEAKER_ID)
            .execute(&mut *conn)
            .await
            .map_err(db)?;
        sqlx::query("UPDATE speakers SET voiceprint = NULL, embedding_model = NULL WHERE id = ?")
            .bind(ME_SPEAKER_ID)
            .execute(&mut *conn)
            .await
            .map_err(db)?;
    }

    compact(&mut conn).await;
    Ok(report)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use chrono::Utc;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-wipe-{}-{}", name, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn session(pool: &SqlitePool, id: &str, folder: &Path, held: bool) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("audio.mp4"), b"audio").unwrap();
        std::fs::write(folder.join("transcripts.json"), b"[]").unwrap();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, folder_path, held_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(id)
        .bind(Utc::now())
        .bind(Utc::now())
        .bind(Utc::now().to_rfc3339())
        .bind(folder.to_string_lossy().to_string())
        .bind(held.then(|| Utc::now().to_rfc3339()))
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp) VALUES (?, ?, 'hello', ?)")
            .bind(format!("t-{id}"))
            .bind(id)
            .bind(Utc::now().to_rfc3339())
            .execute(pool)
            .await
            .unwrap();
    }

    async fn count(pool: &SqlitePool, table: &str) -> i64 {
        let (n,): (i64,) = sqlx::query_as(&format!("SELECT COUNT(*) FROM {table}")).fetch_one(pool).await.unwrap();
        n
    }

    #[test]
    fn the_phrase_must_be_typed() {
        assert!(phrase_matches("delete everything"));
        assert!(phrase_matches("  Delete Everything "));
        assert!(!phrase_matches(""));
        assert!(!phrase_matches("delete"));
        assert!(!phrase_matches("delete everything now"));
    }

    #[tokio::test]
    async fn removes_sessions_files_vocabulary_dictations_and_voices() {
        let pool = test_pool().await;
        let root = tmp("all");
        session(&pool, "a", &root.join("a"), false).await;
        session(&pool, "b", &root.join("b"), false).await;
        sqlx::query("INSERT INTO dictionary (id, term, source, frequency, first_seen, last_seen) VALUES ('d1', 'Bergman', 'user', 1, 'x', 'x')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO dictations (id, text, created_at) VALUES ('x1', 'hello', 'now')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, voiceprint, created_at, updated_at) VALUES ('sp-1', 'Mette', x'00', 'now', 'now')")
            .execute(&pool)
            .await
            .unwrap();

        let seen = std::sync::Mutex::new(Vec::new());
        let report = wipe(&pool, &[root.clone()], |d, t| seen.lock().unwrap().push((d, t))).await.unwrap();

        assert_eq!(report.sessions_deleted, 2);
        assert_eq!(report.sessions_held, 0);
        assert_eq!(report.folders_left, 0);
        assert_eq!(report.vocabulary_deleted, 1);
        assert_eq!(report.dictations_deleted, 1);
        assert_eq!(report.voices_deleted, 1);
        assert_eq!(count(&pool, "meetings").await, 0);
        assert_eq!(count(&pool, "transcripts").await, 0);
        assert_eq!(count(&pool, "dictionary").await, 0);
        assert!(!root.join("a").exists() && !root.join("b").exists());
        assert_eq!(*seen.lock().unwrap(), vec![(0, 2), (1, 2), (2, 2)]);
    }

    #[tokio::test]
    async fn a_session_on_hold_is_kept_and_counted() {
        let pool = test_pool().await;
        let root = tmp("held");
        session(&pool, "evidence", &root.join("evidence"), true).await;
        session(&pool, "plain", &root.join("plain"), false).await;

        let report = wipe(&pool, &[root.clone()], |_, _| {}).await.unwrap();

        assert_eq!(report.sessions_deleted, 1);
        assert_eq!(report.sessions_held, 1);
        assert_eq!(count(&pool, "meetings").await, 1);
        assert!(root.join("evidence/audio.mp4").exists());
        assert!(!root.join("plain").exists());
    }

    #[tokio::test]
    async fn a_folder_outside_the_recordings_roots_is_not_touched_and_is_reported() {
        let pool = test_pool().await;
        let root = tmp("root");
        let elsewhere = tmp("elsewhere");
        session(&pool, "away", &elsewhere.join("away"), false).await;

        let report = wipe(&pool, &[root], |_, _| {}).await.unwrap();

        assert_eq!(report.sessions_deleted, 1);
        assert_eq!(report.folders_left, 1);
        assert!(elsewhere.join("away/audio.mp4").exists());
        assert_eq!(count(&pool, "meetings").await, 0);
    }

    #[tokio::test]
    async fn an_empty_device_is_a_clean_no_op() {
        let pool = test_pool().await;
        let report = wipe(&pool, &[], |_, _| {}).await.unwrap();
        assert_eq!(report, WipeReport::default());
    }
}
