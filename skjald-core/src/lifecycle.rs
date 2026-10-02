//! The duties the Tauri app performs in `setup()` and on a timer, and a native host must call:
//! the retention sweep, "delete audio after the outcome", resuming webhook deliveries, failing
//! summary attempts a crash left pending, and clearing stale transient files.
//!
//! Every duty is idempotent. `run_launch_duties` is the one entry point; the host calls it with
//! the kind of moment it is (`LaunchKind`): a cold start does everything, coming back to the
//! foreground and the once-a-day timer only apply the retention schedule (and only when it has
//! not just run), because the others assume that nothing is running yet and would break live work.
//!
//! "Where does the outcome run" (`effective_process_on`) lives here too: it is the stored choice
//! resolved against whether a Cloud backend exists, the same rule as the Tauri app's
//! `cloud_processing::effective`.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::llm::builtin::BoxFuture;
use crate::outcome::OutcomeHooks;
use crate::settings::kv::{get_setting, set_setting};
use crate::settings::retention::{self, SweepReport};
use crate::sharing::delivery_worker::resume_pending_deliveries;

/// Name of the folder (inside the app data directory) the diarization sink writes transient audio to.
pub const TRANSIENT_SUBDIR: &str = "tmp_diarization";
/// When the retention schedule last ran (RFC3339), in `app_settings`.
pub const LAST_SWEEP_KEY: &str = "lifecycle_last_retention_sweep";

/// Whether a Skjald Cloud backend exists. False until one does (see `cloud/docs`); while it is
/// false a stored "cloud" choice resolves to "device", so nothing claims audio leaves the phone
/// when it does not. The cloud workstream flips this.
pub const CLOUD_BACKEND_AVAILABLE: bool = false;
pub const PROCESS_ON_KEY: &str = "process_on";

/// What kind of moment the host is calling at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
    /// The core was just opened: nothing else is running yet. Every duty runs.
    Cold,
    /// The app came back to the foreground. Only the retention schedule, if it has not just run.
    Foreground,
    /// The once-a-day timer. Only the retention schedule, if a day has nearly passed.
    Daily,
}

impl LaunchKind {
    /// How long the retention schedule must have rested before this moment applies it again.
    fn min_sweep_gap(self) -> Duration {
        match self {
            LaunchKind::Cold => Duration::zero(),
            LaunchKind::Foreground => Duration::hours(1),
            LaunchKind::Daily => Duration::hours(20),
        }
    }
}

#[derive(Debug, Default, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchReport {
    /// None when the schedule was skipped because it ran recently.
    pub retention: Option<SweepReport>,
    /// Summary attempts a crash left pending, now failed (their text is kept).
    pub interrupted_attempts: u64,
    /// Meetings whose speaker separation was left running by a crash, now failed.
    pub stale_diarization: Vec<String>,
    /// Webhook deliveries that were still waiting for a retry and have been scheduled again.
    pub deliveries_resumed: usize,
    /// Whether a stale transient audio folder was removed.
    pub transient_files_cleared: bool,
}

/// Runs the duties for `kind`. Never fails the app: a duty that errors is logged and the rest run.
pub async fn run_launch_duties(
    pool: &SqlitePool,
    data_dir: &Path,
    roots: &[PathBuf],
    kind: LaunchKind,
    now: DateTime<Utc>,
) -> LaunchReport {
    let mut report = LaunchReport::default();

    if kind == LaunchKind::Cold {
        // A PENDING attempt now belongs to a job that died with the previous run. Fail it before
        // the UI can open the session and poll a dead job.
        match SummaryProcessesRepository::fail_interrupted_attempts(pool).await {
            Ok(n) => report.interrupted_attempts = n,
            Err(e) => log::error!("lifecycle: could not fail interrupted attempts: {}", e),
        }
        match MeetingsRepository::sweep_stale_diarization_status(pool).await {
            Ok(ids) => report.stale_diarization = ids,
            Err(e) => log::error!("lifecycle: could not reconcile diarization status: {}", e),
        }
        report.transient_files_cleared = sweep_stale_transient_files(data_dir);
        report.deliveries_resumed = count_pending_deliveries(pool).await;
        resume_pending_deliveries(pool.clone()).await;
    }

    if sweep_is_due(pool, kind, now).await {
        match retention::sweep(pool, now, roots).await {
            Ok(r) => {
                if r != SweepReport::default() {
                    log::info!("lifecycle: retention {:?}", r);
                }
                if let Err(e) = set_setting(pool, LAST_SWEEP_KEY, &now.to_rfc3339()).await {
                    log::warn!("lifecycle: could not record the sweep time: {}", e);
                }
                report.retention = Some(r);
            }
            Err(e) => log::error!("lifecycle: retention sweep failed: {}", e),
        }
    }
    report
}

/// `run_launch_duties` at the current time.
pub async fn run_launch_duties_now(pool: &SqlitePool, data_dir: &Path, roots: &[PathBuf], kind: LaunchKind) -> LaunchReport {
    run_launch_duties(pool, data_dir, roots, kind, Utc::now()).await
}

async fn sweep_is_due(pool: &SqlitePool, kind: LaunchKind, now: DateTime<Utc>) -> bool {
    let last = get_setting(pool, LAST_SWEEP_KEY)
        .await
        .and_then(|v| DateTime::parse_from_rfc3339(&v).ok())
        .map(|d| d.with_timezone(&Utc));
    match last {
        // A clock that went backwards must not stall the schedule for days.
        Some(last) if last <= now => now - last >= kind.min_sweep_gap(),
        _ => true,
    }
}

async fn count_pending_deliveries(pool: &SqlitePool) -> usize {
    crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository::find_due_for_retry(pool)
        .await
        .map(|d| d.len())
        .unwrap_or(0)
}

/// Removes the transient diarization audio a crash left behind. True when something was removed.
pub fn sweep_stale_transient_files(data_dir: &Path) -> bool {
    let root = data_dir.join(TRANSIENT_SUBDIR);
    if !root.exists() {
        return false;
    }
    match std::fs::remove_dir_all(&root) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("lifecycle: could not clear {:?}: {}", root, e);
            false
        }
    }
}

/// Runs "Delete audio after the outcome" when an outcome is written, after the host's own hooks.
/// The deletion is detached: it waits for speaker separation, which can take many minutes, and
/// `outcome-written` must not wait with it.
pub struct RetentionHooks {
    pub inner: Option<std::sync::Arc<dyn OutcomeHooks>>,
    pub roots: Vec<PathBuf>,
}

impl OutcomeHooks for RetentionHooks {
    fn outcome_written<'a>(&'a self, pool: &'a SqlitePool, meeting_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(inner) = &self.inner {
                inner.outcome_written(pool, meeting_id).await;
            }
            let (pool, id, roots) = (pool.clone(), meeting_id.to_string(), self.roots.clone());
            tokio::spawn(async move { retention::after_outcome_written(&pool, &id, &roots).await });
        })
    }
}

/// Where the outcome is processed: the stored choice ("device" or "cloud") resolved against
/// whether a backend exists. This is what the processing record may claim.
pub fn resolve_process_on(stored: Option<&str>, backend_available: bool) -> &'static str {
    match stored.map(str::trim) {
        Some("cloud") if backend_available => "cloud",
        _ => "device",
    }
}

pub async fn effective_process_on(pool: &SqlitePool) -> String {
    resolve_process_on(get_setting(pool, PROCESS_ON_KEY).await.as_deref(), CLOUD_BACKEND_AVAILABLE).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skjald-lifecycle-{}-{}", name, uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A session with audio and a transcript file, `days_ago` days old.
    async fn session(pool: &SqlitePool, root: &Path, id: &str, days_ago: i64, held: bool) -> PathBuf {
        let folder = root.join(id);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("audio.m4a"), b"audio").unwrap();
        std::fs::write(folder.join("transcripts.json"), b"[]").unwrap();
        let started = (Utc::now() - Duration::days(days_ago)).to_rfc3339();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, started_at, folder_path, held_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(id)
            .bind(id)
            .bind(Utc::now())
            .bind(Utc::now())
            .bind(started)
            .bind(folder.to_string_lossy().to_string())
            .bind(held.then(|| "2026-01-01T00:00:00Z".to_string()))
            .execute(pool)
            .await
            .unwrap();
        folder
    }

    #[tokio::test]
    async fn cold_launch_applies_the_schedule_and_skips_held_sessions() {
        let pool = test_pool().await;
        let data = tmp("cold");
        let roots = vec![data.join("skjald-recordings")];
        let old = session(&pool, &roots[0], "old", 40, false).await;
        let held = session(&pool, &roots[0], "held", 40, true).await;
        let fresh = session(&pool, &roots[0], "fresh", 2, false).await;
        set_setting(&pool, "retention_audio", "30d").await.unwrap();

        let report = run_launch_duties(&pool, &data, &roots, LaunchKind::Cold, Utc::now()).await;

        assert_eq!(report.retention.unwrap().recordings_deleted, 1);
        assert!(!old.join("audio.m4a").exists());
        assert!(old.join("transcripts.json").exists(), "text outlives audio");
        assert!(held.join("audio.m4a").exists(), "a legal hold is never swept");
        assert!(fresh.join("audio.m4a").exists());
    }

    #[tokio::test]
    async fn expired_text_removes_the_session_but_not_a_held_one() {
        let pool = test_pool().await;
        let data = tmp("text");
        let roots = vec![data.join("skjald-recordings")];
        session(&pool, &roots[0], "old", 100, false).await;
        session(&pool, &roots[0], "held", 100, true).await;
        set_setting(&pool, "retention_text", "90d").await.unwrap();

        let report = run_launch_duties(&pool, &data, &roots, LaunchKind::Cold, Utc::now()).await;

        assert_eq!(report.retention.unwrap().sessions_deleted, 1);
        let left: Vec<(String,)> = sqlx::query_as("SELECT id FROM meetings").fetch_all(&pool).await.unwrap();
        assert_eq!(left, vec![("held".to_string(),)]);
    }

    #[tokio::test]
    async fn foreground_and_daily_respect_the_schedule_gap() {
        let pool = test_pool().await;
        let data = tmp("gap");
        let roots = vec![data.join("skjald-recordings")];
        let now = Utc::now();
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Cold, now).await.retention.is_some());
        // Half an hour later: neither foreground nor daily sweeps again.
        let soon = now + Duration::minutes(30);
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Foreground, soon).await.retention.is_none());
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Daily, soon).await.retention.is_none());
        // Two hours: foreground does, a day timer still does not.
        let later = now + Duration::hours(2);
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Daily, later).await.retention.is_none());
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Foreground, later).await.retention.is_some());
        // A day on: the timer does.
        let next_day = later + Duration::hours(21);
        assert!(run_launch_duties(&pool, &data, &roots, LaunchKind::Daily, next_day).await.retention.is_some());
    }

    #[tokio::test]
    async fn a_clock_that_went_backwards_does_not_stall_the_schedule() {
        let pool = test_pool().await;
        let data = tmp("clock");
        let now = Utc::now();
        set_setting(&pool, LAST_SWEEP_KEY, &(now + Duration::days(5)).to_rfc3339()).await.unwrap();
        let report = run_launch_duties(&pool, &data, &[], LaunchKind::Foreground, now).await;
        assert!(report.retention.is_some());
    }

    #[tokio::test]
    async fn a_pending_summary_becomes_failed_with_its_text_kept_and_only_at_cold_launch() {
        let pool = test_pool().await;
        let data = tmp("pending");
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'M', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('m', 'pending', ?, ?, '{\"markdown\":\"kept\"}')")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();

        // Coming to the foreground must not fail a job that may be live.
        let fg = run_launch_duties(&pool, &data, &[], LaunchKind::Foreground, Utc::now()).await;
        assert_eq!(fg.interrupted_attempts, 0);
        let status: (String,) = sqlx::query_as("SELECT status FROM summary_processes").fetch_one(&pool).await.unwrap();
        assert_eq!(status.0, "pending");

        let cold = run_launch_duties(&pool, &data, &[], LaunchKind::Cold, Utc::now()).await;
        assert_eq!(cold.interrupted_attempts, 1);
        let row: (String, Option<String>, Option<String>) =
            sqlx::query_as("SELECT status, result, error FROM summary_processes").fetch_one(&pool).await.unwrap();
        assert_eq!(row.0, "failed");
        assert_eq!(row.1.as_deref(), Some("{\"markdown\":\"kept\"}"));
        assert!(row.2.is_some());

        // Idempotent.
        assert_eq!(run_launch_duties(&pool, &data, &[], LaunchKind::Cold, Utc::now()).await.interrupted_attempts, 0);
    }

    #[tokio::test]
    async fn stale_diarization_and_transient_files_are_cleared_at_cold_launch() {
        let pool = test_pool().await;
        let data = tmp("stale");
        std::fs::create_dir_all(data.join(TRANSIENT_SUBDIR).join("m")).unwrap();
        std::fs::write(data.join(TRANSIENT_SUBDIR).join("m").join("mic_only.wav"), b"x").unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, diarization_status) VALUES ('m', 'M', ?, ?, 'running')")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();

        let fg = run_launch_duties(&pool, &data, &[], LaunchKind::Foreground, Utc::now()).await;
        assert!(fg.stale_diarization.is_empty() && !fg.transient_files_cleared);

        let cold = run_launch_duties(&pool, &data, &[], LaunchKind::Cold, Utc::now()).await;
        assert_eq!(cold.stale_diarization, vec!["m".to_string()]);
        assert!(cold.transient_files_cleared);
        assert!(!data.join(TRANSIENT_SUBDIR).exists());
    }

    #[tokio::test]
    async fn pending_deliveries_are_counted_and_rescheduled_at_cold_launch() {
        let pool = test_pool().await;
        let data = tmp("deliveries");
        let now = Utc::now().to_rfc3339();
        // A webhook nobody listens on, and a delivery waiting for a retry in the past.
        sqlx::query("INSERT INTO webhooks (id, url, secret, event_types, created_at, updated_at) VALUES ('w', 'http://127.0.0.1:1/x', 's', '[\"test.ping\"]', ?, ?)")
            .bind(&now)
            .bind(&now)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO webhook_deliveries (id, webhook_id, event_type, payload, status, attempt_count, next_retry_at, created_at, updated_at) VALUES ('d', 'w', 'test.ping', '{}', 'pending', 1, ?, ?, ?)")
            .bind((Utc::now() - Duration::seconds(5)).to_rfc3339())
            .bind(&now)
            .bind(&now)
            .execute(&pool)
            .await
            .unwrap();

        let fg = run_launch_duties(&pool, &data, &[], LaunchKind::Foreground, Utc::now()).await;
        assert_eq!(fg.deliveries_resumed, 0, "only a cold launch resumes: a live retry could be doubled");
        let cold = run_launch_duties(&pool, &data, &[], LaunchKind::Cold, Utc::now()).await;
        assert_eq!(cold.deliveries_resumed, 1);
    }

    #[tokio::test]
    async fn delete_audio_after_the_outcome_runs_from_the_hook_and_respects_holds() {
        let pool = test_pool().await;
        let data = tmp("hook");
        let roots = vec![data.join("skjald-recordings")];
        let a = session(&pool, &roots[0], "a", 1, false).await;
        let held = session(&pool, &roots[0], "held", 1, true).await;
        let hooks = RetentionHooks { inner: None, roots };

        // Off: nothing happens.
        hooks.outcome_written(&pool, "a").await;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(a.join("audio.m4a").exists());

        set_setting(&pool, "delete_audio_after_outcome", "true").await.unwrap();
        hooks.outcome_written(&pool, "held").await;
        hooks.outcome_written(&pool, "a").await;
        for _ in 0..50 {
            if !a.join("audio.m4a").exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(!a.join("audio.m4a").exists());
        assert!(a.join("transcripts.json").exists());
        assert!(held.join("audio.m4a").exists());
    }

    #[test]
    fn process_on_resolves_against_the_backend() {
        assert_eq!(resolve_process_on(None, true), "device");
        assert_eq!(resolve_process_on(Some("device"), true), "device");
        assert_eq!(resolve_process_on(Some("cloud"), false), "device");
        assert_eq!(resolve_process_on(Some(" cloud "), true), "cloud");
    }

    #[tokio::test]
    async fn the_stored_cloud_choice_never_reaches_the_record_without_a_backend() {
        let pool = test_pool().await;
        set_setting(&pool, PROCESS_ON_KEY, "cloud").await.unwrap();
        let expected = if CLOUD_BACKEND_AVAILABLE { "cloud" } else { "device" };
        assert_eq!(effective_process_on(&pool).await, expected);
    }
}
