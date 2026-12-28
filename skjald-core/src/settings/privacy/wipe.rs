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
use crate::settings::retention::{folders_under_roots, remove_session_files, resolve_session_folder};
use serde::Serialize;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

/// What the user types to confirm. Checked here, so a caller that skips the
/// dialog cannot skip the phrase.
pub const CONFIRM_PHRASE: &str = "delete everything";

/// The device owner's own voice; never deleted as "someone else's voice".
const ME_SPEAKER_ID: &str = "speaker-me";

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WipeReport {
    pub sessions_deleted: usize,
    /// Sessions on legal hold, kept.
    pub sessions_held: usize,
    /// Session folders that are still on disk afterwards (outside the recordings
    /// folders, or holding files Skjald did not write).
    pub folders_left: usize,
    /// Sessions whose folder could not be found on disk at all (neither at the stored path nor by
    /// name under the current recordings folders). Nothing was removed for them.
    pub folders_not_found: usize,
    /// Folders no session pointed at (left behind after a restore or an interrupted delete) that
    /// were swept out of the recordings folders.
    pub orphan_folders_removed: usize,
    pub vocabulary_deleted: usize,
    pub dictations_deleted: usize,
    /// Voices removed (named or not), each with its voice print.
    pub voices_deleted: usize,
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
        if let Some(stored) = row.folder_path.as_deref() {
            match resolve_session_folder(Path::new(stored), roots) {
                Some(folder) => {
                    remove_session_files(&folder, roots);
                    if folder.exists() {
                        report.folders_left += 1;
                    }
                }
                None if Path::new(stored).exists() => report.folders_left += 1, // outside the recordings folders
                None => report.folders_not_found += 1,
            }
        }
        delete_session_rows(&mut conn, &row.id).await.map_err(db)?;
        report.sessions_deleted += 1;
        progress(i + 1, total);
    }

    // Folders nothing points at any more. Held sessions are still rows, so their folders (matched
    // by name, like above) are kept.
    let keep: std::collections::HashSet<String> =
        sqlx::query_as::<_, (String,)>("SELECT folder_path FROM meetings WHERE folder_path IS NOT NULL")
            .fetch_all(&mut *conn)
            .await
            .map_err(db)?
            .into_iter()
            .filter_map(|(p,)| Path::new(&p).file_name().map(|n| n.to_string_lossy().to_string()))
            .collect();
    for (name, path) in folders_under_roots(roots) {
        if keep.contains(&name) {
            continue;
        }
        remove_session_files(&path, roots);
        if path.exists() {
            report.folders_left += 1;
        } else {
            report.orphan_folders_removed += 1;
        }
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

        sqlx::query(
            "INSERT INTO quotes (id, meeting_id, start_seconds, end_seconds, text, created_at)
             VALUES ('q1', 'a', 1, 2, 'hello', 'now')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let seen = std::sync::Mutex::new(Vec::new());
        let report = wipe(&pool, &[root.clone()], |d, t| seen.lock().unwrap().push((d, t))).await.unwrap();

        assert_eq!(report.sessions_deleted, 2);
        assert_eq!(count(&pool, "quotes").await, 0);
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
    async fn finds_folders_by_name_when_the_container_moved_and_sweeps_orphans() {
        let pool = test_pool().await;
        let root = tmp("moved");
        // The row points at the old container; the files live under the current root.
        let old = tmp("oldcontainer").join("Standup_2026");
        session(&pool, "a", &old, false).await;
        std::fs::rename(&old, root.join("Standup_2026")).unwrap();
        // A held session whose folder also moved must survive the sweep.
        let old_held = tmp("oldheld").join("Evidence_2026");
        session(&pool, "h", &old_held, true).await;
        std::fs::rename(&old_held, root.join("Evidence_2026")).unwrap();
        // A folder no row points at, and a session whose files are gone entirely.
        std::fs::create_dir_all(root.join("Orphan_2026")).unwrap();
        std::fs::write(root.join("Orphan_2026").join("audio.mp4"), b"x").unwrap();
        let gone = tmp("gonecontainer").join("Gone_2026");
        session(&pool, "gone", &gone, false).await;
        std::fs::remove_dir_all(&gone).unwrap();

        let report = wipe(&pool, &[root.clone()], |_, _| {}).await.unwrap();
        assert_eq!(report.sessions_deleted, 2);
        assert_eq!(report.sessions_held, 1);
        assert_eq!(report.folders_not_found, 1);
        assert_eq!(report.orphan_folders_removed, 1);
        assert_eq!(report.folders_left, 0);
        assert!(!root.join("Standup_2026").exists());
        assert!(!root.join("Orphan_2026").exists());
        assert!(root.join("Evidence_2026").join("audio.mp4").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_sweep_never_follows_a_symlink_out_of_the_recordings_folder() {
        let pool = test_pool().await;
        let root = tmp("link");
        let outside = tmp("outside");
        std::fs::write(outside.join("precious.json"), b"{}").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("Sneaky_2026")).unwrap();
        let report = wipe(&pool, &[root.clone()], |_, _| {}).await.unwrap();
        assert_eq!(report.orphan_folders_removed, 0);
        assert!(outside.join("precious.json").exists());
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
