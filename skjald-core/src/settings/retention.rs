//! Keep & delete: Skjald forgets on a schedule the user sets.
//!
//! Two independent schedules: recordings (audio) and transcripts & outcomes
//! (text), each 7 / 30 / 90 days or keep. Text outliving audio is the expected
//! default. Deleting audio never deletes the transcript, the outcome or the
//! consent record; when text expires the whole session goes. A session on hold
//! is skipped by the schedule, "Free up" and "Delete audio after the outcome".
//! The sweep runs at launch and once a day; it is not a live timer.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};

use super::kv::{get_setting, set_setting};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Period {
    #[serde(rename = "7d")]
    Days7,
    #[serde(rename = "30d")]
    Days30,
    #[serde(rename = "90d")]
    Days90,
    #[serde(rename = "keep")]
    Keep,
}

impl Period {
    fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(s.to_string())).ok()
    }
    fn key(self) -> &'static str {
        match self {
            Period::Days7 => "7d",
            Period::Days30 => "30d",
            Period::Days90 => "90d",
            Period::Keep => "keep",
        }
    }
    pub fn duration(self) -> Option<Duration> {
        match self {
            Period::Days7 => Some(Duration::days(7)),
            Period::Days30 => Some(Duration::days(30)),
            Period::Days90 => Some(Duration::days(90)),
            Period::Keep => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetentionSettings {
    pub audio: Period,
    pub text: Period,
    pub delete_audio_after_outcome: bool,
}

impl Default for RetentionSettings {
    /// Nothing is deleted until the user picks a schedule. (The design shows
    /// "recordings 30 days" as a default, but applying that on first launch
    /// would silently delete every existing user's older recordings.)
    fn default() -> Self {
        Self { audio: Period::Keep, text: Period::Keep, delete_audio_after_outcome: false }
    }
}

pub async fn load_settings(pool: &SqlitePool) -> RetentionSettings {
    let defaults = RetentionSettings::default();
    RetentionSettings {
        audio: get_setting(pool, "retention_audio").await.and_then(|v| Period::parse(&v)).unwrap_or(defaults.audio),
        text: get_setting(pool, "retention_text").await.and_then(|v| Period::parse(&v)).unwrap_or(defaults.text),
        delete_audio_after_outcome: get_setting(pool, "delete_audio_after_outcome").await.as_deref() == Some("true"),
    }
}

/// A session as retention sees it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Row {
    id: String,
    title: String,
    created_at: DateTime<Utc>,
    started_at: Option<String>,
    folder_path: Option<String>,
    held_at: Option<String>,
}

impl Row {
    fn start(&self) -> DateTime<Utc> {
        self.started_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(self.created_at)
    }
    fn audio_files(&self) -> Vec<PathBuf> {
        self.folder_path.as_deref().map(|f| audio_files_in(Path::new(f))).unwrap_or_default()
    }
}

async fn rows(pool: &SqlitePool) -> Result<Vec<Row>, sqlx::Error> {
    sqlx::query_as::<_, Row>("SELECT id, title, created_at, started_at, folder_path, held_at FROM meetings")
        .fetch_all(pool)
        .await
}

const AUDIO_EXTENSIONS: &[&str] = &["mp4", "m4a", "wav", "mp3", "flac", "ogg", "aac", "caf", "opus", "webm", "mkv", "wma"];

/// Audio files directly in a session folder. Transcript and metadata files
/// (json, md) are never matched, so deleting these keeps the text.
fn audio_files_in(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .map(|e| AUDIO_EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()))
                            .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// True for a folder strictly inside one of `roots` (never a root itself).
/// A path read from the database is only ever deleted from if this holds.
pub fn inside_roots(folder: &Path, roots: &[PathBuf]) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .any(|root| folder != root && folder.starts_with(&root))
}

/// Where a session's folder really is now. The database stores an absolute path, but the app's
/// container path changes after a backup restore, a device migration or a reinstall, so the stored
/// path can point at nothing. When it does not exist, the folder is looked up by its own name
/// (title and start time) directly under each recordings root. Returns `None` when the folder
/// cannot be found; never returns a path that is not strictly inside a root, and never a symlink.
pub fn resolve_session_folder(stored: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    if stored.exists() {
        return inside_roots(stored, roots).then(|| stored.to_path_buf());
    }
    let name = stored.file_name()?;
    roots.iter().map(|r| r.join(name)).find(|candidate| {
        std::fs::symlink_metadata(candidate).map(|m| m.is_dir() && !m.file_type().is_symlink()).unwrap_or(false)
            && inside_roots(candidate, roots)
    })
}

/// Real (non-symlink) folders directly under the roots, as `(name, path)`.
pub fn folders_under_roots(roots: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for root in roots {
        let Ok(entries) = std::fs::read_dir(root) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            let real_dir = std::fs::symlink_metadata(&path)
                .map(|m| m.is_dir() && !m.file_type().is_symlink())
                .unwrap_or(false);
            if real_dir && inside_roots(&path, roots) {
                out.push((e.file_name().to_string_lossy().to_string(), path));
            }
        }
    }
    out
}

/// Removes what Skjald writes into a session folder (audio, transcript and
/// metadata files, checkpoints), then the folder if nothing else is left. Never
/// a blind recursive delete of a path read from the database, and nothing
/// outside the recordings folders.
pub fn remove_session_files(folder: &Path, roots: &[PathBuf]) {
    if !inside_roots(folder, roots) {
        log::warn!("retention: not touching {:?}, outside the recordings folders", folder);
        return;
    }
    let ours = |p: &Path| {
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        AUDIO_EXTENSIONS.contains(&ext.as_str()) || matches!(ext.as_str(), "json" | "md")
    };
    if let Ok(entries) = std::fs::read_dir(folder) {
        for path in entries.flatten().map(|e| e.path()) {
            if path.is_file() && ours(&path) {
                let _ = std::fs::remove_file(&path);
            } else if path.is_dir() && path.file_name().map(|n| n == ".checkpoints").unwrap_or(false) {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }
    let _ = std::fs::remove_dir(folder); // only succeeds when empty
}

fn delete_audio(row: &Row, roots: &[PathBuf]) -> usize {
    match row.folder_path.as_deref() {
        Some(folder) if inside_roots(Path::new(folder), roots) => {}
        _ => return 0,
    }
    let mut n = 0;
    for file in row.audio_files() {
        match std::fs::remove_file(&file) {
            Ok(()) => n += 1,
            Err(e) => log::warn!("retention: could not delete {:?}: {}", file, e),
        }
    }
    n
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SweepReport {
    pub recordings_deleted: usize,
    pub sessions_deleted: usize,
}

/// Applies the schedule once. Held sessions are skipped.
pub async fn sweep(pool: &SqlitePool, now: DateTime<Utc>, roots: &[PathBuf]) -> Result<SweepReport, sqlx::Error> {
    let settings = load_settings(pool).await;
    let mut report = SweepReport::default();
    for row in rows(pool).await? {
        if row.held_at.is_some() {
            continue;
        }
        let age = now - row.start();
        if let Some(limit) = settings.text.duration() {
            if age > limit {
                if let Some(folder) = row.folder_path.as_deref() {
                    remove_session_files(Path::new(folder), roots);
                }
                if delete_meeting_rows(pool, &row.id).await? {
                    report.sessions_deleted += 1;
                }
                continue;
            }
        }
        if let Some(limit) = settings.audio.duration() {
            if age > limit && delete_audio(&row, roots) > 0 {
                report.recordings_deleted += 1;
            }
        }
    }
    Ok(report)
}

/// How long "Delete audio after the outcome" waits for speaker separation,
/// which reads the recording and can outlast a fast (cloud) outcome.
const DIARIZATION_WAIT: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// "Delete audio after the outcome": called once an outcome is written.
pub async fn after_outcome_written(pool: &SqlitePool, meeting_id: &str, roots: &[PathBuf]) {
    if !load_settings(pool).await.delete_audio_after_outcome {
        return;
    }
    // Never pull the audio out from under a diarization run still reading it.
    let started = std::time::Instant::now();
    loop {
        let status: Option<(String,)> = sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
        match status {
            Some((s,)) if s == "running" => {
                if started.elapsed() > DIARIZATION_WAIT {
                    log::warn!("retention: diarization still running for {}; keeping its audio", meeting_id);
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_secs(10)).await;
            }
            Some(_) => break,
            None => return, // deleted meanwhile
        }
    }
    if let Ok(rows) = rows(pool).await {
        if let Some(row) = rows.into_iter().find(|r| r.id == meeting_id && r.held_at.is_none()) {
            delete_audio(&row, roots);
        }
    }
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldRow {
    pub id: String,
    pub title: String,
    /// RFC3339 when held; None when it follows the schedule.
    pub held_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionView {
    pub settings: RetentionSettings,
    /// Recordings the schedule deletes next, and when (the earliest day).
    pub next_count: usize,
    pub next_date: Option<String>,
    /// Held sessions, then the next ones due, for the hold list.
    pub holds: Vec<HoldRow>,
}

pub async fn view(pool: &SqlitePool) -> Result<RetentionView, sqlx::Error> {
    let settings = load_settings(pool).await;
    let rows = rows(pool).await?;
    // Next recordings to go: expiry day of each unheld session that still has audio.
    let mut due: Vec<(DateTime<Utc>, &Row)> = match settings.audio.duration() {
        Some(limit) => rows
            .iter()
            .filter(|r| r.held_at.is_none() && !r.audio_files().is_empty())
            .map(|r| (r.start() + limit, r))
            .collect(),
        None => vec![],
    };
    due.sort_by_key(|(when, _)| *when);
    let (next_count, next_date) = match due.first() {
        Some((first, _)) => {
            let day = first.date_naive();
            (due.iter().filter(|(w, _)| w.date_naive() == day).count(), Some(first.to_rfc3339()))
        }
        None => (0, None),
    };
    let mut holds: Vec<HoldRow> = rows
        .iter()
        .filter(|r| r.held_at.is_some())
        .map(|r| HoldRow { id: r.id.clone(), title: r.title.clone(), held_at: r.held_at.clone() })
        .collect();
    holds.extend(due.iter().take(5).map(|(_, r)| HoldRow { id: r.id.clone(), title: r.title.clone(), held_at: None }));
    Ok(RetentionView { settings, next_count, next_date, holds })
}

/// Stores any of the three retention settings, then applies the (possibly shorter) schedule at
/// once: a shorter schedule applies now, not tomorrow.
pub async fn set_retention(
    pool: &SqlitePool,
    roots: &[PathBuf],
    audio: Option<String>,
    text: Option<String>,
    delete_audio_after_outcome: Option<bool>,
) -> Result<RetentionView, String> {
    for (key, value) in [("retention_audio", audio), ("retention_text", text)] {
        if let Some(value) = value {
            let period = Period::parse(&value).ok_or_else(|| format!("Unknown period: {}", value))?;
            set_setting(pool, key, period.key()).await.map_err(|e| e.to_string())?;
        }
    }
    if let Some(on) = delete_audio_after_outcome {
        set_setting(pool, "delete_audio_after_outcome", if on { "true" } else { "false" })
            .await
            .map_err(|e| e.to_string())?;
    }
    sweep(pool, Utc::now(), roots).await.map_err(|e| e.to_string())?;
    view(pool).await.map_err(|e| e.to_string())
}

/// What a change of schedule would delete right away, so the screen can ask
/// before a single tap removes months of sessions.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetentionImpact {
    /// Sessions whose transcript and outcome would go (and their audio).
    pub sessions: usize,
    /// Further sessions that would only lose their recording.
    pub recordings: usize,
}

fn impact(rows: &[Row], settings: &RetentionSettings, now: DateTime<Utc>) -> RetentionImpact {
    let mut out = RetentionImpact { sessions: 0, recordings: 0 };
    for row in rows.iter().filter(|r| r.held_at.is_none()) {
        let age = now - row.start();
        if settings.text.duration().is_some_and(|limit| age > limit) {
            out.sessions += 1;
        } else if settings.audio.duration().is_some_and(|limit| age > limit) && !row.audio_files().is_empty() {
            out.recordings += 1;
        }
    }
    out
}

pub async fn preview_retention(
    pool: &SqlitePool,
    audio: Option<String>,
    text: Option<String>,
) -> Result<RetentionImpact, String> {
    let mut settings = load_settings(pool).await;
    if let Some(a) = audio {
        settings.audio = Period::parse(&a).ok_or_else(|| format!("Unknown period: {}", a))?;
    }
    if let Some(t) = text {
        settings.text = Period::parse(&t).ok_or_else(|| format!("Unknown period: {}", t))?;
    }
    let rows = rows(pool).await.map_err(|e| e.to_string())?;
    Ok(impact(&rows, &settings, Utc::now()))
}

/// SYNC: a hold is local to the device (design OPEN LH1, recommended (c)), so this records nothing in
/// the sync journal.
pub async fn set_hold(pool: &SqlitePool, meeting_id: &str, held: bool) -> Result<(), String> {
    sqlx::query("UPDATE meetings SET held_at = ? WHERE id = ?")
        .bind(if held { Some(Utc::now().to_rfc3339()) } else { None })
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Failed to update the hold: {}", e))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageView {
    pub sessions: usize,
    pub bytes: u64,
    pub audio_bytes: u64,
}

fn folder_bytes(folder: &Path) -> u64 {
    std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| {
                    let p = e.path();
                    if p.is_dir() {
                        folder_bytes(&p)
                    } else {
                        e.metadata().map(|m| m.len()).unwrap_or(0)
                    }
                })
                .sum()
        })
        .unwrap_or(0)
}

pub async fn storage(pool: &SqlitePool) -> Result<StorageView, String> {
    let rows = rows(pool).await.map_err(|e| e.to_string())?;
    let mut view = StorageView { sessions: rows.len(), bytes: 0, audio_bytes: 0 };
    for row in &rows {
        if let Some(folder) = row.folder_path.as_deref() {
            view.bytes += folder_bytes(Path::new(folder));
        }
        view.audio_bytes += row.audio_files().iter().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum::<u64>();
    }
    Ok(view)
}

/// "Free up": deletes every recording except held ones; keeps all text.
pub async fn free_up_audio(pool: &SqlitePool, roots: &[PathBuf]) -> Result<usize, String> {
    let rows = rows(pool).await.map_err(|e| e.to_string())?;
    Ok(rows.iter().filter(|r| r.held_at.is_none()).map(|r| (delete_audio(r, roots) > 0) as usize).sum())
}

/// SYNC: deliberately records nothing in the sync journal. Decision 5 (T-28): a retention sweep
/// removes only this device's copy and never tombstones, so the other devices keep the meeting
/// (`sync::rules::tombstones_remote(Retention)` is false). When sync is on this becomes an eviction
/// (`sync::rules::retention_removal`); that is not wired yet, so the sweep stays a hard delete.
///
/// The meeting row and what hangs off it, in one transaction (what the Tauri app's
/// `MeetingsRepository::delete_meeting` does; the sweep needs it without the repository).
async fn delete_meeting_rows(pool: &SqlitePool, meeting_id: &str) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let exists: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Ok(false);
    }
    for table in ["outcome_ticks", "transcript_chunks", "summary_processes", "transcripts", "webhook_deliveries"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE meeting_id = ?"))
            .bind(meeting_id)
            .execute(&mut *tx)
            .await?;
    }
    let result = sqlx::query("DELETE FROM meetings WHERE id = ?").bind(meeting_id).execute(&mut *tx).await?;
    // With sync on this is an eviction: remembered as removed here, never tombstoned, never brought
    // back by a pull. With sync off (always, today) it does nothing.
    crate::sync::mark_evicted(&mut tx, meeting_id).await?;
    tx.commit().await?;
    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn resolves_a_folder_by_name_when_the_container_moved() {
        let base = std::env::temp_dir().join(format!("skjald-resolve-{}", uuid::Uuid::new_v4()));
        let root = base.join("new").join("skjald-recordings");
        std::fs::create_dir_all(root.join("Standup_2026")).unwrap();
        let stale = base.join("old").join("skjald-recordings").join("Standup_2026");
        let found = resolve_session_folder(&stale, &[root.clone()]).unwrap();
        assert_eq!(found.canonicalize().unwrap(), root.join("Standup_2026").canonicalize().unwrap());
        // Present at its stored path: that one is used. Missing everywhere: None.
        assert!(resolve_session_folder(&root.join("Standup_2026"), &[root.clone()]).is_some());
        assert!(resolve_session_folder(&base.join("old").join("Other_2026"), &[root.clone()]).is_none());
        // A stored path that exists but is outside the roots is refused, not re-pointed.
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(resolve_session_folder(&elsewhere, &[root.clone()]).is_none());
        // A root itself is never a session folder.
        assert!(resolve_session_folder(&root, &[root.clone()]).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_by_the_same_name_is_not_followed() {
        let base = std::env::temp_dir().join(format!("skjald-resolve-link-{}", uuid::Uuid::new_v4()));
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("Standup_2026")).unwrap();
        assert!(resolve_session_folder(&base.join("old").join("Standup_2026"), &[root]).is_none());
    }

    async fn session(pool: &SqlitePool, id: &str, days_ago: i64, folder: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("audio.mp4"), b"audio").unwrap();
        std::fs::write(folder.join("transcripts.json"), b"[]").unwrap();
        let started = (Utc::now() - Duration::days(days_ago)).to_rfc3339();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at, folder_path) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(id)
            .bind(id)
            .bind(Utc::now())
            .bind(Utc::now())
            .bind(started)
            .bind(folder.to_string_lossy().to_string())
            .execute(pool)
            .await
            .unwrap();
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-retention-{}-{}", name, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn nothing_is_deleted_until_a_schedule_is_chosen() {
        let pool = test_pool().await;
        assert_eq!(load_settings(&pool).await, RetentionSettings::default());
        let root = tmp("default");
        session(&pool, "ancient", 400, &root.join("ancient")).await;
        assert_eq!(sweep(&pool, Utc::now(), &[root.clone()]).await.unwrap(), SweepReport::default());
        assert!(root.join("ancient/audio.mp4").exists());
    }

    #[tokio::test]
    async fn expired_audio_goes_but_text_stays() {
        let pool = test_pool().await;
        set_setting(&pool, "retention_audio", "30d").await.unwrap();
        let root = tmp("audio");
        session(&pool, "old", 40, &root.join("old")).await;
        session(&pool, "new", 3, &root.join("new")).await;

        let r = sweep(&pool, Utc::now(), &[root.clone()]).await.unwrap();

        assert_eq!(r, SweepReport { recordings_deleted: 1, sessions_deleted: 0 });
        assert!(!root.join("old/audio.mp4").exists());
        assert!(root.join("old/transcripts.json").exists());
        assert!(root.join("new/audio.mp4").exists());
    }

    #[tokio::test]
    async fn expired_text_removes_the_session_unless_held() {
        let pool = test_pool().await;
        let root = tmp("text");
        set_setting(&pool, "retention_text", "7d").await.unwrap();
        session(&pool, "gone", 10, &root.join("gone")).await;
        session(&pool, "held", 10, &root.join("held")).await;
        sqlx::query("UPDATE meetings SET held_at = 'x' WHERE id = 'held'").execute(&pool).await.unwrap();

        let r = sweep(&pool, Utc::now(), &[root.clone()]).await.unwrap();

        assert_eq!(r.sessions_deleted, 1);
        assert!(!root.join("gone").exists());
        assert!(root.join("held/audio.mp4").exists());
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings").fetch_one(&pool).await.unwrap();
        assert_eq!(n, 1);
    }

    #[tokio::test]
    async fn nothing_outside_the_recordings_folders_is_touched() {
        let pool = test_pool().await;
        set_setting(&pool, "retention_text", "7d").await.unwrap();
        set_setting(&pool, "retention_audio", "7d").await.unwrap();
        let root = tmp("guard");
        let elsewhere = tmp("elsewhere");
        // A legacy row pointing at the recordings folder itself, and one outside it.
        session(&pool, "root", 10, &root).await;
        session(&pool, "outside", 10, &elsewhere).await;

        sweep(&pool, Utc::now(), &[root.clone()]).await.unwrap();

        assert!(root.join("audio.mp4").exists());
        assert!(elsewhere.join("audio.mp4").exists());
    }

    #[tokio::test]
    async fn preview_counts_what_a_shorter_schedule_deletes_now() {
        let pool = test_pool().await;
        let root = tmp("impact");
        session(&pool, "old", 40, &root.join("old")).await;
        session(&pool, "mid", 10, &root.join("mid")).await;
        session(&pool, "new", 1, &root.join("new")).await;
        let rows = rows(&pool).await.unwrap();
        let settings = RetentionSettings { audio: Period::Days7, text: Period::Days30, delete_audio_after_outcome: false };
        assert_eq!(impact(&rows, &settings, Utc::now()), RetentionImpact { sessions: 1, recordings: 1 });
        assert_eq!(impact(&rows, &RetentionSettings::default(), Utc::now()), RetentionImpact { sessions: 0, recordings: 0 });
    }

    #[tokio::test]
    async fn next_deletion_counts_the_earliest_day() {
        let pool = test_pool().await;
        set_setting(&pool, "retention_audio", "30d").await.unwrap();
        let root = tmp("next");
        session(&pool, "a", 25, &root.join("a")).await;
        session(&pool, "b", 25, &root.join("b")).await;
        session(&pool, "c", 2, &root.join("c")).await;
        let v = view(&pool).await.unwrap();
        assert_eq!(v.next_count, 2);
        assert!(v.next_date.is_some());
        assert_eq!(v.holds.len(), 3);
    }
}
