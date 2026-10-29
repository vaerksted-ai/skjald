//! A take Skjald Cloud cannot write up yet waits on the device and is retried.
//!
//! The rule (DECISIONS.md, settled 11 Oct 2026): when a Cloud-only person's take cannot go to Cloud
//! (offline, not signed in, no plan, plan lapsed, hours used up, server error) the recording stays on
//! the device, the upload is retried automatically, and **nothing is ever deleted**. Home says why it
//! waits and offers to write it up on the phone instead.
//!
//! ## One retry mechanism
//! There are two stages and each has exactly one owner:
//! * **Not uploaded yet** (this module). `meetings.cloud_wait_reason` is set. [`retry_waiting`] is the
//!   host's entry point (launch, foreground, network change, after sign-in or a plan change). When a
//!   take is due it calls the ordinary [`super::jobs::start_job`]; from then on it is a normal job.
//! * **Uploaded** (`cloud_jobs` row with an id, or an upload the background session still owns). That is
//!   `jobs::resume_pending`'s: this module never touches a meeting that has a `cloud_jobs` row.
//!
//! The waiting state ends when the service accepted the audio (`jobs::pending::set_job_id` calls
//! [`clear`]) or when the person moves the take to the phone ([`write_up_on_phone`]). A failure of the
//! upload calls [`record_failure`] (from `jobs::run`) which sets the reason again and the backoff.
//!
//! ## Reasons
//! | reason    | kind      | retried when                                                         |
//! |-----------|-----------|----------------------------------------------------------------------|
//! | offline   | transient | backoff, and at once on a network change                             |
//! | server    | transient | backoff (a 429's Retry-After is honoured)                            |
//! | unknown   | transient | backoff                                                              |
//! | no_plan   | blocked   | the plan changed or a plan now shows in the cached account status    |
//! | quota     | blocked   | the plan changed, or a new month began (the period resets)           |
//! | sign_in   | blocked   | the person signed in (a connection is stored again)                  |
//!
//! Nothing here removes audio, a meeting, a transcript or the failure text of another path; it only
//! writes the five columns the `add_cloud_waiting` migration added.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::SqlitePool;

use super::jobs::{self, JobEnv};
use super::processing::{self, CloudError, ProcessOn};

/// Why a take is waiting. The words are stable: the host reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    Offline,
    NoPlan,
    Quota,
    Server,
    SignIn,
    Unknown,
}

impl WaitReason {
    pub fn as_str(self) -> &'static str {
        match self {
            WaitReason::Offline => "offline",
            WaitReason::NoPlan => "no_plan",
            WaitReason::Quota => "quota",
            WaitReason::Server => "server",
            WaitReason::SignIn => "sign_in",
            WaitReason::Unknown => "unknown",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word.trim() {
            "offline" => WaitReason::Offline,
            "no_plan" => WaitReason::NoPlan,
            "quota" => WaitReason::Quota,
            "server" => WaitReason::Server,
            "sign_in" => WaitReason::SignIn,
            "unknown" => WaitReason::Unknown,
            _ => return None,
        })
    }

    /// Retried by itself with a backoff. The others wait for the person (or the month).
    pub fn is_transient(self) -> bool {
        matches!(self, WaitReason::Offline | WaitReason::Server | WaitReason::Unknown)
    }

    /// What the failure of an upload means for the take. `None` for a cancel: the person stopped it,
    /// so it is not "waiting" (the existing Cancelled path keeps the take as it did).
    pub fn from_error(error: &CloudError) -> Option<Self> {
        Some(match error {
            CloudError::Cancelled => return None,
            CloudError::NoPlan => WaitReason::NoPlan,
            CloudError::QuotaExceeded => WaitReason::Quota,
            CloudError::SignInRequired | CloudError::NotSignedIn | CloudError::NotAvailable => WaitReason::SignIn,
            CloudError::Capacity | CloudError::RateLimited { .. } => WaitReason::Server,
            CloudError::Service(_) if jobs::is_unreachable(error) => WaitReason::Offline,
            CloudError::Service(_) => WaitReason::Server,
            CloudError::UpgradeRequired { .. } | CloudError::JobGone => WaitReason::Unknown,
        })
    }
}

/// How long to wait after the n-th failed attempt (1-based): 30 s, 2 min, 10 min, 30 min, 2 h, then 6 h.
pub fn backoff(attempts: i64) -> Duration {
    const STEPS: [i64; 6] = [30, 120, 600, 1800, 7200, 21600];
    let i = (attempts.max(1) as usize - 1).min(STEPS.len() - 1);
    Duration::seconds(STEPS[i])
}

/// What woke the retry. Decides which waiting reasons are tried right away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Launch,
    Foreground,
    NetworkChange,
    SignedIn,
    PlanChanged,
    /// The person asked ("Try now"): everything is tried.
    Manual,
}

impl Trigger {
    pub fn from_word(word: &str) -> Self {
        match word.trim() {
            "network" | "network_change" => Trigger::NetworkChange,
            "signed_in" => Trigger::SignedIn,
            "plan" | "plan_changed" => Trigger::PlanChanged,
            "foreground" => Trigger::Foreground,
            "manual" => Trigger::Manual,
            _ => Trigger::Launch,
        }
    }
}

/// What the retry knows without asking the network.
#[derive(Debug, Clone, Copy)]
pub struct Signals {
    /// A service address and a token are stored.
    pub connected: bool,
    /// The cached account status shows a plan (`None`: no status cached yet).
    pub has_plan: Option<bool>,
}

/// Whether a waiting take should be tried now. Pure: the state machine in one place.
pub fn is_due(
    reason: WaitReason,
    since: &str,
    next_at: Option<&str>,
    trigger: Trigger,
    signals: Signals,
    now: DateTime<Utc>,
) -> bool {
    if trigger == Trigger::Manual {
        return true;
    }
    let backoff_over = || next_at.and_then(parse).map_or(true, |t| now >= t);
    match reason {
        WaitReason::NoPlan => matches!(trigger, Trigger::PlanChanged | Trigger::SignedIn) || signals.has_plan == Some(true),
        WaitReason::SignIn => matches!(trigger, Trigger::SignedIn | Trigger::PlanChanged) || signals.connected,
        WaitReason::Quota => trigger == Trigger::PlanChanged || since < processing::start_of_month(now).as_str(),
        WaitReason::Offline => trigger == Trigger::NetworkChange || backoff_over(),
        WaitReason::Server | WaitReason::Unknown => backoff_over(),
    }
}

fn parse(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).ok().map(|t| t.with_timezone(&Utc))
}

/// One waiting take, as the host shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingMeeting {
    pub meeting_id: String,
    pub reason: WaitReason,
    pub transient: bool,
    /// RFC3339, when it started waiting.
    pub since: String,
    pub attempts: i64,
    pub next_attempt_at: Option<String>,
}

type Row = (String, String, Option<String>, i64, Option<String>);

fn waiting_from(r: Row) -> Option<WaitingMeeting> {
    let reason = WaitReason::from_word(&r.1)?;
    Some(WaitingMeeting {
        meeting_id: r.0,
        reason,
        transient: reason.is_transient(),
        since: r.2.unwrap_or_default(),
        attempts: r.3,
        next_attempt_at: r.4,
    })
}

const SELECT: &str = "SELECT id, cloud_wait_reason, cloud_wait_since, cloud_wait_attempts, cloud_wait_next_at FROM meetings";

/// Every waiting take, oldest first.
pub async fn list(pool: &SqlitePool) -> Vec<WaitingMeeting> {
    sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE cloud_wait_reason IS NOT NULL AND cloud_wait_reason != '' ORDER BY created_at ASC"))
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(waiting_from)
        .collect()
}

pub async fn get(pool: &SqlitePool, meeting_id: &str) -> Option<WaitingMeeting> {
    sqlx::query_as::<_, Row>(&format!("{SELECT} WHERE id = ? AND cloud_wait_reason IS NOT NULL AND cloud_wait_reason != ''"))
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .and_then(waiting_from)
}

pub async fn is_waiting(pool: &SqlitePool, meeting_id: &str) -> bool {
    get(pool, meeting_id).await.is_some()
}

/// The person chose "write it up on the phone instead" for this take: Cloud leaves it alone.
pub async fn on_phone(pool: &SqlitePool, meeting_id: &str) -> bool {
    sqlx::query_scalar::<_, Option<i64>>("SELECT write_on_phone FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
        .map_or(false, |v| v != 0)
}

/// Ends the waiting state (the service has the audio). Idempotent; keeps `write_on_phone` and everything else.
pub async fn clear(pool: &SqlitePool, meeting_id: &str) {
    let _ = sqlx::query(
        "UPDATE meetings SET cloud_wait_reason = NULL, cloud_wait_since = NULL, cloud_wait_attempts = 0, cloud_wait_next_at = NULL
         WHERE id = ? AND cloud_wait_reason IS NOT NULL",
    )
    .bind(meeting_id)
    .execute(pool)
    .await;
}

/// Whether a take can wait: it has audio on the device and no transcript, the person did not move it to the
/// phone, and the service holds nothing for it (a `cloud_jobs` row is `resume_pending`'s).
async fn can_wait(pool: &SqlitePool, meeting_id: &str) -> bool {
    if on_phone(pool, meeting_id).await || jobs::pending::get(pool, meeting_id).await.is_some() {
        return false;
    }
    let row: Option<(Option<String>, i64)> = sqlx::query_as(
        "SELECT folder_path, (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = meetings.id) FROM meetings WHERE id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let Some((Some(folder), 0)) = row else { return false };
    !folder.trim().is_empty() && crate::audio_files::find_audio_file(std::path::Path::new(&folder)).is_ok()
}

/// Marks the take as waiting for `reason`. `attempted` counts an upload that was just tried (it moves the
/// backoff); `retry_after_secs` is a server's own wish. Returns false (and changes nothing) when the take
/// cannot wait. Never touches audio.
pub async fn mark_waiting(
    pool: &SqlitePool,
    meeting_id: &str,
    reason: WaitReason,
    attempted: bool,
    retry_after_secs: u64,
    now: DateTime<Utc>,
) -> bool {
    if !can_wait(pool, meeting_id).await {
        return false;
    }
    let (attempts,): (i64,) = sqlx::query_as("SELECT cloud_wait_attempts FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_one(pool)
        .await
        .unwrap_or((0,));
    let attempts = attempts + attempted as i64;
    let next_at = reason
        .is_transient()
        .then(|| (now + backoff(attempts).max(Duration::seconds(retry_after_secs as i64))).to_rfc3339());
    let done = sqlx::query(
        "UPDATE meetings SET cloud_wait_reason = ?, cloud_wait_since = COALESCE(cloud_wait_since, ?),
                cloud_wait_attempts = ?, cloud_wait_next_at = ?
         WHERE id = ?",
    )
    .bind(reason.as_str())
    .bind(now.to_rfc3339())
    .bind(attempts)
    .bind(next_at)
    .bind(meeting_id)
    .execute(pool)
    .await;
    if done.map_or(true, |d| d.rows_affected() == 0) {
        return false;
    }
    // The upload had begun to show the take as "being written"; it is waiting instead. A written outcome
    // (a row with a result) is never touched.
    let _ = sqlx::query("DELETE FROM summary_processes WHERE meeting_id = ? AND LOWER(status) = 'pending' AND (result IS NULL OR result = '')")
        .bind(meeting_id)
        .execute(pool)
        .await;
    true
}

/// An upload failed (`jobs::run`). Puts the take into the waiting state when it can wait and the error is one
/// that waits; returns whether it did, so the caller does not also mark the take failed.
pub async fn record_failure(pool: &SqlitePool, meeting_id: &str, error: &CloudError) -> bool {
    let Some(reason) = WaitReason::from_error(error) else { return false };
    // Only a take that was chosen for Cloud waits for it; Ask each time and a stray retry keep the old path.
    if !wants_cloud_for_take(pool, meeting_id).await {
        return false;
    }
    let retry_after = if let CloudError::RateLimited { retry_after_secs } = error { *retry_after_secs } else { 0 };
    mark_waiting(pool, meeting_id, reason, true, retry_after, Utc::now()).await
}

async fn wants_cloud_for_take(pool: &SqlitePool, meeting_id: &str) -> bool {
    match processing::load(pool).await {
        ProcessOn::CloudOnly => true,
        ProcessOn::Cloud => true,
        ProcessOn::Ask => processing::meeting_choice(pool, meeting_id).await == Some(true),
        ProcessOn::Device => false,
    }
}

/// Whether the next take should only be recorded (no speech engine needed, the audio goes to Cloud when it
/// stops, or waits): Cloud only always; Cloud when no engine is installed; a connected Cloud with an engine
/// keeps its live transcript and is written up from the text.
pub async fn should_record_only(pool: &SqlitePool, has_transcriber: bool) -> bool {
    match processing::load(pool).await {
        ProcessOn::CloudOnly => true,
        ProcessOn::Cloud => !has_transcriber,
        _ => false,
    }
}

/// After Stop of a cloud take: start the upload, or wait. Not connected, or the account is known to have no
/// plan, means the take waits without sending anything.
pub async fn start_or_wait(env: &JobEnv, pool: &SqlitePool, meeting_id: &str) {
    let now = Utc::now();
    if !super::run::is_configured(pool).await {
        mark_waiting(pool, meeting_id, WaitReason::SignIn, false, 0, now).await;
        return;
    }
    if let Err(e) = jobs::start_job(env, pool, meeting_id, None, None).await {
        log::error!("Could not start the cloud job for {meeting_id}: {e}");
        if processing::effective_for_meeting(pool, meeting_id).await == ProcessOn::Cloud {
            mark_waiting(pool, meeting_id, WaitReason::Unknown, true, 0, now).await;
        }
    }
}

/// What one [`retry_waiting`] pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryReport {
    pub waiting: usize,
    /// Uploads started (each is an ordinary job from here on).
    pub started: usize,
    /// Left waiting because their reason has not cleared or the backoff is not over.
    pub not_due: usize,
}

async fn signals(pool: &SqlitePool) -> Signals {
    let has_plan = crate::settings::kv::get_setting(pool, super::account::STATUS_CACHE_KEY)
        .await
        .and_then(|s| serde_json::from_str::<super::account::CloudStatus>(&s).ok())
        .map(|s| s.tier.is_some());
    Signals { connected: super::run::is_configured(pool).await, has_plan }
}

/// The host's single entry point: call at launch, when the app comes to the front, on a network change and
/// after sign-in or a plan change. Idempotent and cheap when nothing waits: a take already in flight, or
/// with a `cloud_jobs` row, is skipped, so a repeated call never uploads twice. Never deletes anything.
pub async fn retry_waiting(env: &JobEnv, pool: &SqlitePool, trigger: Trigger) -> RetryReport {
    retry_waiting_at(env, pool, trigger, Utc::now()).await
}

pub async fn retry_waiting_at(env: &JobEnv, pool: &SqlitePool, trigger: Trigger, now: DateTime<Utc>) -> RetryReport {
    let mut report = RetryReport::default();
    let rows = list(pool).await;
    report.waiting = rows.len();
    if rows.is_empty() {
        return report;
    }
    let signals = signals(pool).await;
    for w in rows {
        if jobs::is_in_flight(&w.meeting_id) || jobs::pending::get(pool, &w.meeting_id).await.is_some() {
            continue;
        }
        // The person moved away from Cloud (to "On phone" or an Ask each time answer of no): the take is handed to
        // the phone, where it joins the takes waiting for the speech model. Nothing is deleted.
        if !wants_cloud_for_take(pool, &w.meeting_id).await {
            let _ = write_up_on_phone(pool, &w.meeting_id).await;
            continue;
        }
        if !is_due(w.reason, &w.since, w.next_attempt_at.as_deref(), trigger, signals, now) {
            report.not_due += 1;
            continue;
        }
        if !signals.connected {
            mark_waiting(pool, &w.meeting_id, WaitReason::SignIn, false, 0, now).await;
            report.not_due += 1;
            continue;
        }
        // Provisional backoff: a second trigger while this attempt runs does not start another.
        if !mark_waiting(pool, &w.meeting_id, w.reason, true, 0, now).await {
            continue;
        }
        match jobs::start_job(env, pool, &w.meeting_id, None, None).await {
            Ok(true) => report.started += 1,
            Ok(false) => {}
            Err(e) => log::info!("Waiting take {} not started: {e}", w.meeting_id),
        }
    }
    report
}

/// "Write it up on this phone instead": Cloud leaves the take alone and it joins the takes that wait for the
/// speech model (`onboarding::sessions_waiting_for_model`, which the host already finishes once a model is on
/// the device). The audio is not touched. Refused while the service holds the audio.
pub async fn write_up_on_phone(pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    if jobs::is_in_flight(meeting_id) || jobs::pending::get(pool, meeting_id).await.is_some() {
        return Err("Skjald Cloud already has this recording and is writing it up.".to_string());
    }
    let reason = format!(
        "Waiting for the speech model on this phone. {}",
        crate::recording::session::NO_ENGINE_DETAIL
    );
    let done = sqlx::query(
        "UPDATE meetings SET write_on_phone = 1, cloud_wait_reason = NULL, cloud_wait_since = NULL,
                cloud_wait_attempts = 0, cloud_wait_next_at = NULL,
                transcription_error = CASE WHEN (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = meetings.id) = 0 THEN ? ELSE transcription_error END
         WHERE id = ?",
    )
    .bind(reason)
    .bind(meeting_id)
    .execute(pool)
    .await
    .map_err(|e| format!("Could not move this recording to the phone: {e}"))?;
    if done.rows_affected() == 0 {
        return Err("This meeting no longer exists.".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::Host;
    use crate::outcome::{NoHooks, OutcomeEnv};
    use crate::settings::kv::set_setting;
    use crate::test_support::test_pool;
    use std::sync::Arc;

    struct QuietHost;
    impl Host for QuietHost {
        fn emit(&self, _: &str, _: serde_json::Value) {}
        fn app_data_dir(&self) -> std::path::PathBuf {
            std::env::temp_dir()
        }
    }

    fn env() -> JobEnv {
        JobEnv::new(OutcomeEnv { host: Arc::new(QuietHost), builtin: None, hooks: Arc::new(NoHooks) })
    }

    const AUDIO: &[u8] = b"the only copy of the meeting";

    /// A meeting with audio in its folder and no transcript: a take that was only recorded.
    async fn seed(pool: &SqlitePool, dir: &tempfile::TempDir, id: &str) -> std::path::PathBuf {
        let folder = dir.path().join(id);
        std::fs::create_dir_all(&folder).unwrap();
        let audio = folder.join("audio.m4a");
        std::fs::write(&audio, AUDIO).unwrap();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, 'T', '2026-10-12T10:00:00Z', '2026-10-12T10:00:00Z', ?)")
            .bind(id)
            .bind(folder.to_string_lossy().to_string())
            .execute(pool)
            .await
            .unwrap();
        audio
    }

    async fn cloud_only(pool: &SqlitePool) {
        set_setting(pool, processing::PROCESS_ON_KEY, "cloud_only").await.unwrap();
    }

    fn at(s: &str) -> DateTime<Utc> {
        parse(s).unwrap()
    }

    #[test]
    fn every_error_maps_to_a_reason_and_only_a_cancel_does_not_wait() {
        let m = WaitReason::from_error;
        assert_eq!(m(&CloudError::Service("Could not reach Skjald Cloud: offline".into())), Some(WaitReason::Offline));
        assert_eq!(m(&CloudError::Service("HTTP 502".into())), Some(WaitReason::Server));
        assert_eq!(m(&CloudError::Capacity), Some(WaitReason::Server));
        assert_eq!(m(&CloudError::RateLimited { retry_after_secs: 9 }), Some(WaitReason::Server));
        assert_eq!(m(&CloudError::NoPlan), Some(WaitReason::NoPlan));
        assert_eq!(m(&CloudError::QuotaExceeded), Some(WaitReason::Quota));
        assert_eq!(m(&CloudError::SignInRequired), Some(WaitReason::SignIn));
        assert_eq!(m(&CloudError::NotSignedIn), Some(WaitReason::SignIn));
        assert_eq!(m(&CloudError::UpgradeRequired { min_version: None }), Some(WaitReason::Unknown));
        assert_eq!(m(&CloudError::Cancelled), None);
        for r in [WaitReason::Offline, WaitReason::NoPlan, WaitReason::Quota, WaitReason::Server, WaitReason::SignIn, WaitReason::Unknown] {
            assert_eq!(WaitReason::from_word(r.as_str()), Some(r), "the words round-trip");
        }
        assert!(WaitReason::Offline.is_transient() && WaitReason::Server.is_transient() && WaitReason::Unknown.is_transient());
        assert!(!WaitReason::NoPlan.is_transient() && !WaitReason::Quota.is_transient() && !WaitReason::SignIn.is_transient());
    }

    #[test]
    fn the_backoff_grows_and_is_capped() {
        let secs: Vec<i64> = (1..=9).map(|n| backoff(n).num_seconds()).collect();
        assert_eq!(secs, vec![30, 120, 600, 1800, 7200, 21600, 21600, 21600, 21600]);
        assert_eq!(backoff(0).num_seconds(), 30, "never negative or zero");
    }

    #[test]
    fn what_makes_each_reason_due() {
        let now = at("2026-10-12T12:00:00Z");
        let since = "2026-10-12T10:00:00Z";
        let off = Signals { connected: false, has_plan: None };
        let on = Signals { connected: true, has_plan: Some(true) };
        let no_plan = Signals { connected: true, has_plan: Some(false) };
        let later = Some("2026-10-12T13:00:00Z");
        let past = Some("2026-10-12T11:00:00Z");
        // transient: the backoff, and a network change for offline only
        assert!(!is_due(WaitReason::Offline, since, later, Trigger::Foreground, on, now));
        assert!(is_due(WaitReason::Offline, since, later, Trigger::NetworkChange, on, now));
        assert!(is_due(WaitReason::Offline, since, past, Trigger::Launch, on, now));
        assert!(!is_due(WaitReason::Server, since, later, Trigger::NetworkChange, on, now), "a server error is not hammered");
        assert!(is_due(WaitReason::Server, since, past, Trigger::Foreground, on, now));
        assert!(is_due(WaitReason::Unknown, since, None, Trigger::Launch, on, now));
        // no plan: only when a plan shows or the plan changed
        assert!(!is_due(WaitReason::NoPlan, since, None, Trigger::Launch, no_plan, now));
        assert!(!is_due(WaitReason::NoPlan, since, None, Trigger::NetworkChange, no_plan, now));
        assert!(is_due(WaitReason::NoPlan, since, None, Trigger::Foreground, on, now));
        assert!(is_due(WaitReason::NoPlan, since, None, Trigger::PlanChanged, no_plan, now));
        // sign in
        assert!(!is_due(WaitReason::SignIn, since, None, Trigger::Launch, off, now));
        assert!(is_due(WaitReason::SignIn, since, None, Trigger::Launch, on, now));
        assert!(is_due(WaitReason::SignIn, since, None, Trigger::SignedIn, off, now));
        // quota: next month, or a plan change
        assert!(!is_due(WaitReason::Quota, since, None, Trigger::Launch, on, now));
        assert!(is_due(WaitReason::Quota, since, None, Trigger::PlanChanged, on, now));
        assert!(is_due(WaitReason::Quota, since, None, Trigger::Launch, on, at("2026-11-01T00:00:01Z")));
        // the person asking tries everything
        for r in [WaitReason::Offline, WaitReason::NoPlan, WaitReason::Quota, WaitReason::Server, WaitReason::SignIn, WaitReason::Unknown] {
            assert!(is_due(r, since, later, Trigger::Manual, off, now));
        }
    }

    #[tokio::test]
    async fn a_failure_waits_with_the_reason_and_never_touches_the_audio() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let audio = seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        let errors = [
            CloudError::Service("Could not reach Skjald Cloud: offline".into()),
            CloudError::Service("HTTP 500".into()),
            CloudError::NoPlan,
            CloudError::QuotaExceeded,
            CloudError::SignInRequired,
            CloudError::RateLimited { retry_after_secs: 90000 },
            CloudError::Service("Could not reach Skjald Cloud: timeout".into()),
        ];
        let mut since = None;
        for (i, e) in errors.iter().enumerate() {
            assert!(record_failure(&pool, "m1", e).await, "{e:?} waits");
            let w = get(&pool, "m1").await.unwrap();
            assert_eq!(Some(w.reason), WaitReason::from_error(e));
            assert_eq!(w.attempts, i as i64 + 1, "each failed upload is counted");
            assert_eq!(w.next_attempt_at.is_some(), w.transient, "only transient reasons get a retry time");
            since = since.or(Some(w.since.clone()));
            assert_eq!(Some(w.since), since, "the waiting-since time is kept across retries");
            // the audio, the meeting and its (empty) failure text are exactly as they were
            assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
            let (err, n): (Option<String>, i64) =
                sqlx::query_as("SELECT transcription_error, (SELECT COUNT(*) FROM meetings) FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
            assert_eq!((err, n), (None, 1), "waiting is not a failure");
        }
        let failed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM summary_processes WHERE LOWER(status) = 'failed'").fetch_one(&pool).await.unwrap();
        assert_eq!(failed, 0, "the take is never marked failed");
        // a long Retry-After is honoured over the backoff
        sqlx::query("UPDATE meetings SET cloud_wait_attempts = 0 WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert!(record_failure(&pool, "m1", &CloudError::RateLimited { retry_after_secs: 90000 }).await);
        let next = at(&get(&pool, "m1").await.unwrap().next_attempt_at.unwrap());
        assert!(next > Utc::now() + Duration::hours(24));
        assert!(audio.exists());
    }

    #[tokio::test]
    async fn a_cancel_a_take_with_a_transcript_or_a_device_choice_does_not_wait() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        assert!(!record_failure(&pool, "m1", &CloudError::Cancelled).await);
        sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time) VALUES ('t1', 'm1', 'hello', 'x', 0)")
            .execute(&pool)
            .await
            .unwrap();
        assert!(!record_failure(&pool, "m1", &CloudError::NoPlan).await, "a take with lines is written again from its text, not waiting");
        sqlx::query("DELETE FROM transcripts").execute(&pool).await.unwrap();
        set_setting(&pool, processing::PROCESS_ON_KEY, "device").await.unwrap();
        assert!(!record_failure(&pool, "m1", &CloudError::NoPlan).await, "chosen on the phone: Cloud's failure is not this take's");
        set_setting(&pool, processing::PROCESS_ON_KEY, "cloud_only").await.unwrap();
        std::fs::remove_file(dir.path().join("m1/audio.m4a")).unwrap();
        assert!(!record_failure(&pool, "m1", &CloudError::NoPlan).await, "no audio, nothing to wait for");
        assert!(list(&pool).await.is_empty());
    }

    #[tokio::test]
    async fn signed_out_the_take_waits_for_sign_in_and_a_repeat_changes_nothing() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let audio = seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        start_or_wait(&env(), &pool, "m1").await;
        let w = get(&pool, "m1").await.unwrap();
        assert_eq!((w.reason, w.attempts), (WaitReason::SignIn, 0), "nothing was sent, so nothing was attempted");
        for t in [Trigger::Launch, Trigger::Foreground, Trigger::NetworkChange, Trigger::Manual, Trigger::Launch] {
            let r = retry_waiting(&env(), &pool, t).await;
            assert_eq!((r.waiting, r.started), (1, 0), "{t:?}: still signed out, nothing starts");
            let again = get(&pool, "m1").await.unwrap();
            assert_eq!((again.reason, again.attempts, again.since.clone()), (WaitReason::SignIn, 0, w.since.clone()));
        }
        assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
        assert!(jobs::pending::get(&pool, "m1").await.is_none(), "nothing was queued as a job");
    }

    #[tokio::test]
    async fn signing_in_makes_it_a_normal_job_that_fails_back_to_waiting_and_never_runs_twice() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let audio = seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        mark_waiting(&pool, "m1", WaitReason::SignIn, false, 0, Utc::now()).await;
        // Signed in, but the service address answers nothing: offline.
        set_setting(&pool, super::super::run::URL_KEY, "http://127.0.0.1:9").await.unwrap();
        set_setting(&pool, super::super::run::TOKEN_KEY, "tok").await.unwrap();
        let r = retry_waiting(&env(), &pool, Trigger::SignedIn).await;
        assert_eq!(r.started, 1);
        // The upload runs in the background and fails; wait for the waiting state to settle on a reason.
        let mut waited = None;
        for _ in 0..200 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let w = get(&pool, "m1").await.unwrap();
            if w.reason != WaitReason::SignIn && !jobs::is_in_flight("m1") {
                waited = Some(w);
                break;
            }
        }
        let w = waited.expect("the failed upload leaves the take waiting with a reason");
        assert_eq!(w.reason, WaitReason::Offline);
        assert!(w.attempts >= 1 && w.next_attempt_at.is_some());
        assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
        // Backoff not over: a launch or a foreground starts nothing; a network change does.
        assert_eq!(retry_waiting(&env(), &pool, Trigger::Foreground).await.started, 0);
        // A take that already has a job row is resume_pending's, never started again.
        jobs::pending::begin(&pool, "m1", "k").await.unwrap();
        assert_eq!(retry_waiting(&env(), &pool, Trigger::Manual).await.started, 0);
        // The service accepting the audio ends the waiting state.
        jobs::pending::set_job_id(&pool, "m1", "job-1").await.unwrap();
        assert!(!is_waiting(&pool, "m1").await);
        assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
    }

    #[tokio::test]
    async fn writing_up_on_the_phone_hands_the_take_to_the_model_wait_and_keeps_the_audio() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let audio = seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        set_setting(&pool, super::super::run::URL_KEY, "http://127.0.0.1:9").await.unwrap();
        set_setting(&pool, super::super::run::TOKEN_KEY, "tok").await.unwrap();
        assert_eq!(processing::effective_for_meeting(&pool, "m1").await, ProcessOn::Cloud);
        mark_waiting(&pool, "m1", WaitReason::NoPlan, false, 0, Utc::now()).await;
        write_up_on_phone(&pool, "m1").await.unwrap();
        write_up_on_phone(&pool, "m1").await.unwrap();
        assert!(!is_waiting(&pool, "m1").await);
        assert_eq!(processing::effective_for_meeting(&pool, "m1").await, ProcessOn::Device, "Cloud leaves it alone");
        assert_eq!(crate::onboarding::sessions_waiting_for_model(&pool).await.unwrap(), vec!["m1".to_string()]);
        assert!(!record_failure(&pool, "m1", &CloudError::NoPlan).await);
        assert_eq!(retry_waiting(&env(), &pool, Trigger::Manual).await.waiting, 0);
        assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
        assert!(write_up_on_phone(&pool, "gone").await.is_err());
    }

    #[tokio::test]
    async fn choosing_the_phone_hands_waiting_takes_over_instead_of_leaving_them_stuck() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        let audio = seed(&pool, &dir, "m1").await;
        cloud_only(&pool).await;
        mark_waiting(&pool, "m1", WaitReason::NoPlan, false, 0, Utc::now()).await;
        set_setting(&pool, processing::PROCESS_ON_KEY, "device").await.unwrap();
        let r = retry_waiting(&env(), &pool, Trigger::Launch).await;
        assert_eq!(r.started, 0);
        assert!(!is_waiting(&pool, "m1").await);
        assert_eq!(crate::onboarding::sessions_waiting_for_model(&pool).await.unwrap(), vec!["m1".to_string()]);
        assert_eq!(std::fs::read(&audio).unwrap(), AUDIO);
    }

    #[tokio::test]
    async fn a_take_the_service_holds_cannot_be_moved_to_the_phone() {
        let pool = test_pool().await;
        let dir = tempfile::tempdir().unwrap();
        seed(&pool, &dir, "m1").await;
        jobs::pending::begin(&pool, "m1", "k").await.unwrap();
        assert!(write_up_on_phone(&pool, "m1").await.is_err());
        assert!(!on_phone(&pool, "m1").await);
    }

    #[tokio::test]
    async fn only_cloud_only_or_cloud_without_an_engine_records_without_one() {
        let pool = test_pool().await;
        assert!(!should_record_only(&pool, false).await, "on the phone");
        cloud_only(&pool).await;
        assert!(should_record_only(&pool, true).await && should_record_only(&pool, false).await);
        set_setting(&pool, processing::PROCESS_ON_KEY, "cloud").await.unwrap();
        assert!(!should_record_only(&pool, true).await, "an engine keeps its live transcript");
        assert!(should_record_only(&pool, false).await);
        set_setting(&pool, processing::PROCESS_ON_KEY, "ask").await.unwrap();
        assert!(!should_record_only(&pool, false).await);
    }

    #[tokio::test]
    async fn the_migration_leaves_existing_meetings_not_waiting() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('old', 'T', 'x', 'x')").execute(&pool).await.unwrap();
        assert!(list(&pool).await.is_empty());
        assert!(!on_phone(&pool, "old").await);
        clear(&pool, "old").await;
        clear(&pool, "old").await;
    }
}
