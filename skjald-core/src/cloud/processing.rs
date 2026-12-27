//! Settings › "Write-ups": where a meeting is transcribed and written up.
//!
//! Four modes, stored under [`PROCESS_ON_KEY`] with stable words:
//!
//! | word         | Settings label | what it means                                                   |
//! |--------------|----------------|-----------------------------------------------------------------|
//! | `device`     | On phone       | nothing leaves the device                                       |
//! | `ask`        | Ask each time  | each meeting is asked after Done; the answer is stored on it    |
//! | `cloud`      | Cloud          | every new meeting goes to Skjald Cloud                          |
//! | `cloud_only` | Cloud only     | as Cloud, and no model is downloaded (the onboarding choice)    |
//!
//! Device is the default. Cloud is the paid plan's alternative: the audio is uploaded to Skjald
//! Cloud (`cloud/` in this repo), which sends back a transcript and an outcome. This module holds
//! the preference and the client contract; `cloud_client` is the HTTP client and `cloud_run`
//! stores what comes back. Cloud only takes effect when a service URL and token are stored
//! (`cloud_run::connection`), and until then:
//!
//! - `ask` and `cloud` cannot be saved (`set` refuses them); `cloud_only` can, because onboarding
//!   sets it before anyone has signed in (the take then waits on the device, see
//!   [`resolve`]), and
//! - a stored Cloud is treated as Device ([`effective`]), so the processing record and every
//!   privacy sentence built from it never claim Cloud when the audio in fact stays here.
//!
//! `ask` resolves per meeting ([`effective_for_meeting`]): the choice stored on the meeting
//! (`meetings.cloud_choice`, [`set_meeting_choice`]) wins, and a meeting nobody answered for stays
//! on the device. With no mode stored at all the default follows the person: Cloud only when
//! onboarding said so ([`FIRST_RUN_CHOICE_KEY`]), Ask once a plan exists, else Device
//! ([`default_mode`]).
//!
//! The contract, implemented by `cloud/` (documented in its README; change both together):
//!
//! ```text
//! POST   /v1/jobs               audio (resumable upload) + metadata  -> { jobId }
//! GET    /v1/jobs/{id}          -> { status, transcribedUntil }
//! GET    /v1/jobs/{id}/result   -> { transcript, outcome }
//! DELETE /v1/jobs/{id}          removes the uploaded audio
//! Authorization: Bearer <session token, or a static beta key>
//! X-Skjald-Client: ios/<version> | macos/<version>   (every request)
//! ```

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::settings::kv::{get_setting, set_setting};

pub const PROCESS_ON_KEY: &str = "process_on";

/// What onboarding stored for "Where should Skjald do the work?": `phone` or `cloud_only`. Written by
/// the onboarding flow (`onboarding_set_first_run_choice`); read here only while no mode is stored.
pub const FIRST_RUN_CHOICE_KEY: &str = "first_run_choice";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessOn {
    Device,
    Ask,
    Cloud,
    CloudOnly,
}

impl ProcessOn {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcessOn::Device => "device",
            ProcessOn::Ask => "ask",
            ProcessOn::Cloud => "cloud",
            ProcessOn::CloudOnly => "cloud_only",
        }
    }

    /// The mode for one of the four words, or `None` for anything else (a damaged value, an
    /// older build's word).
    pub fn from_word(word: &str) -> Option<Self> {
        match word.trim() {
            "device" => Some(ProcessOn::Device),
            "ask" => Some(ProcessOn::Ask),
            "cloud" => Some(ProcessOn::Cloud),
            "cloud_only" => Some(ProcessOn::CloudOnly),
            _ => None,
        }
    }

    /// Anything that is not exactly one of the four words is Device: a missing or damaged value
    /// must never send audio anywhere.
    pub fn parse(stored: Option<&str>) -> Self {
        stored.and_then(Self::from_word).unwrap_or(ProcessOn::Device)
    }

    /// Whether every new meeting is meant for Skjald Cloud (Cloud and Cloud only).
    pub fn wants_cloud(self) -> bool {
        matches!(self, ProcessOn::Cloud | ProcessOn::CloudOnly)
    }
}

/// The mode when none is stored: Cloud only when onboarding chose it, Ask each time once there is
/// a plan, otherwise the phone (DECISIONS.md, "Where write-ups happen").
pub fn default_mode(first_run_choice: Option<&str>, has_plan: bool) -> ProcessOn {
    if first_run_choice.map(str::trim) == Some("cloud_only") {
        ProcessOn::CloudOnly
    } else if has_plan {
        ProcessOn::Ask
    } else {
        ProcessOn::Device
    }
}

/// Whether the last `GET /v1/me` the service answered carried a plan (the cached status).
async fn has_plan(pool: &SqlitePool) -> bool {
    get_setting(pool, super::account::STATUS_CACHE_KEY)
        .await
        .and_then(|s| serde_json::from_str::<super::account::CloudStatus>(&s).ok())
        .map_or(false, |s| s.tier.is_some())
}

/// What the person chose.
pub async fn load(pool: &SqlitePool) -> ProcessOn {
    match get_setting(pool, PROCESS_ON_KEY).await.as_deref().and_then(ProcessOn::from_word) {
        Some(mode) => mode,
        None => default_mode(get_setting(pool, FIRST_RUN_CHOICE_KEY).await.as_deref(), has_plan(pool).await),
    }
}

/// What actually happens to the audio of a meeting nobody answered for: Cloud when the choice
/// wants it and there is something to send it to (a service URL and token stored, see
/// `cloud_run`), else Device. Ask each time resolves to Device here: the meeting's own answer is
/// [`resolve_for_meeting`]'s business.
pub fn resolve(chosen: ProcessOn, backend_available: bool) -> ProcessOn {
    if backend_available && chosen.wants_cloud() { ProcessOn::Cloud } else { ProcessOn::Device }
}

/// [`resolve`] for one meeting: with Ask each time the answer stored on the meeting decides
/// (`None`, no answer yet, is the device); any other mode ignores it.
pub fn resolve_for_meeting(chosen: ProcessOn, backend_available: bool, meeting_choice: Option<bool>) -> ProcessOn {
    match chosen {
        ProcessOn::Ask if backend_available && meeting_choice == Some(true) => ProcessOn::Cloud,
        ProcessOn::Ask => ProcessOn::Device,
        other => resolve(other, backend_available),
    }
}

pub async fn effective(pool: &SqlitePool) -> ProcessOn {
    resolve(load(pool).await, super::run::is_configured(pool).await)
}

/// Where this meeting's audio goes: [`resolve_for_meeting`] with its stored answer.
pub async fn effective_for_meeting(pool: &SqlitePool, meeting_id: &str) -> ProcessOn {
    // "Write it up on the phone instead" (`waiting::write_up_on_phone`) takes this meeting out of Cloud.
    if super::waiting::on_phone(pool, meeting_id).await {
        return ProcessOn::Device;
    }
    resolve_for_meeting(load(pool).await, super::run::is_configured(pool).await, meeting_choice(pool, meeting_id).await)
}

/// The word for the watch's context: "ask" while Ask each time can really lead to Cloud (so the
/// watch words its screens neutrally), else what happens ("device" or "cloud").
pub fn watch_process_on(setting: &ProcessOnSetting) -> &'static str {
    if setting.chosen == ProcessOn::Ask && setting.available { "ask" } else { setting.effective.as_str() }
}

// --- Per meeting ---------------------------------------------------------------------

/// The answer stored on a meeting ("Use Cloud for this one" / "Keep on phone"), if any.
pub async fn meeting_choice(pool: &SqlitePool, meeting_id: &str) -> Option<bool> {
    sqlx::query_scalar::<_, Option<i64>>("SELECT cloud_choice FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
        .map(|v| v != 0)
}

/// Stores the answer for one meeting. It only matters while the mode is Ask each time.
pub async fn set_meeting_choice(pool: &SqlitePool, meeting_id: &str, cloud: bool) -> Result<(), String> {
    let done = sqlx::query("UPDATE meetings SET cloud_choice = ? WHERE id = ?")
        .bind(cloud as i64)
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| format!("Could not save the choice for this meeting: {e}"))?;
    if done.rows_affected() == 0 {
        return Err("This meeting no longer exists.".to_string());
    }
    Ok(())
}

/// Remembers that this meeting's audio started going up to Skjald Cloud (`cloud_upload_started_at`).
/// Written when an upload starts, before the service answers, so a failed or cancelled upload still
/// counts as Cloud having had a hand in the meeting: its tag must never claim ON DEVICE. Idempotent,
/// and the first moment is kept.
pub async fn mark_cloud_upload_started(pool: &SqlitePool, meeting_id: &str) {
    let now = chrono::Utc::now().to_rfc3339();
    let _ = sqlx::query("UPDATE meetings SET cloud_upload_started_at = ? WHERE id = ? AND cloud_upload_started_at IS NULL")
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await;
}

/// Remembers that this meeting's transcript or outcome came from Skjald Cloud (`cloud_processed_at`).
/// Called when a cloud result is stored; idempotent.
pub async fn mark_cloud_processed(pool: &SqlitePool, meeting_id: &str) {
    let now = chrono::Utc::now().to_rfc3339();
    let _ = sqlx::query("UPDATE meetings SET cloud_processed_at = ? WHERE id = ? AND cloud_processed_at IS NULL")
        .bind(now)
        .bind(meeting_id)
        .execute(pool)
        .await;
}

/// How many meetings Skjald Cloud processed since the first of this month (local calendar month of
/// `now`, in UTC): the "Sent to Cloud this month" row.
pub async fn cloud_meetings_since(pool: &SqlitePool, since_rfc3339: &str) -> u64 {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM meetings WHERE cloud_processed_at IS NOT NULL AND cloud_processed_at >= ?")
        .bind(since_rfc3339)
        .fetch_one(pool)
        .await
        .unwrap_or(0)
        .max(0) as u64
}

/// The first instant of the month `now` is in, RFC3339 in UTC.
pub fn start_of_month(now: chrono::DateTime<chrono::Utc>) -> String {
    use chrono::{Datelike, TimeZone};
    chrono::Utc.with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0).single().unwrap_or(now).to_rfc3339()
}

pub async fn cloud_meetings_this_month(pool: &SqlitePool) -> u64 {
    cloud_meetings_since(pool, &start_of_month(chrono::Utc::now())).await
}

// --- The client contract -------------------------------------------------------------

/// What accompanies the audio. Nothing else about the person or the device is sent.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct JobRequest {
    /// Always "auto": transcription language is auto only.
    pub language: String,
    /// The person's vocabulary, so names come out spelled as they spell them.
    pub vocabulary: Vec<String>,
    /// Markers dropped while recording, in milliseconds from the start.
    pub markers_ms: Vec<u64>,
    /// "iphone", "ipad", "mac" or "watch".
    pub source: String,
    /// The meeting's summary language; absent lets the model follow the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_language: Option<String>,
    /// How many people the person said were in the room. Absent lets the service work it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_count: Option<u32>,
    /// The other attendees of the calendar event the meeting is linked to (never the person). The service
    /// gives them to the write-up as spelling hints. Left off the wire when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attendees: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobHandle {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    Queued,
    Transcribing,
    Writing,
    Done,
    Failed,
    /// `DELETE /v1/jobs/{id}` stopped it (contract v3).
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    pub status: JobState,
    /// Seconds of audio transcribed so far: what "The write-up stopped 31 minutes in" reads.
    pub transcribed_until: f64,
}

/// One spoken line, in the shape the local pipeline produces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultLine {
    pub start: f64,
    pub end: f64,
    pub speaker: Option<String>,
    pub text: String,
}

/// One voice the service found (contract v3, Diarization): an averaged, L2-normalised embedding
/// made with the same model as the voice prints on the device, so the device can match it. It is
/// matched against the prints stored here and never leaves the device again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSpeaker {
    /// `S1`, `S2`...: what `transcript[].speaker` says.
    pub id: String,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default, deserialize_with = "null_as_default")]
    pub embedding: Vec<f32>,
    #[serde(default)]
    pub embedding_model: String,
}

/// `null` reads as the empty value (a job whose diarization failed may say `speakers: null`).
fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobResult {
    pub transcript: Vec<ResultLine>,
    /// Who spoke (contract v3). Empty when the service did not diarize.
    #[serde(default, deserialize_with = "null_as_default")]
    pub speakers: Vec<CloudSpeaker>,
    /// The outcome, as the JSON the local writer produces.
    pub outcome: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CloudError {
    #[error("Cloud processing is not available yet.")]
    NotAvailable,
    /// No session token is stored at all.
    #[error("Skjald Cloud is not signed in.")]
    NotSignedIn,
    /// The service refused the session token (401): the person is signed out and must sign in again.
    #[error("Sign in to use Skjald Cloud")]
    SignInRequired,
    /// 426 `upgrade_required`: this build is older than the service accepts.
    #[error("Update Skjald to keep using Cloud")]
    UpgradeRequired { min_version: Option<String> },
    /// The job was cancelled here or on another device, or the service no longer has it.
    #[error("Cancelled")]
    Cancelled,
    /// 404 or 410 on a job: the service has no such job (never had it, or its 24 hours are over).
    #[error("Skjald Cloud no longer has this recording's result.")]
    JobGone,
    #[error("The cloud service answered with an error: {0}")]
    Service(String),
    /// 402 `no_plan`: the free trial's words are used and there is no subscription.
    /// (The frontend classifier, `cloudState.ts`, matches "needs a plan".)
    #[error("Skjald Cloud needs a plan. Your free words are used up.")]
    NoPlan,
    /// 402 `quota_exceeded`: the plan's words for this period are gone. (The classifier matches
    /// "words for this month are used up".)
    #[error("Your plan's words for this month are used up. The recording stays on this device.")]
    QuotaExceeded,
    /// 503 `capacity`: the service has stopped taking work for today.
    #[error("Skjald Cloud is full for today. Try again tomorrow, or process this one on the device.")]
    Capacity,
    /// 429: too many requests; `Retry-After` in seconds (0 when the service gave none).
    #[error("Skjald Cloud asked us to wait. Try again in {} seconds.", retry_after_secs)]
    RateLimited { retry_after_secs: u64 },
}

/// A client for Skjald Cloud. The audio is read from `audio_path` and uploaded by the
/// implementation; nothing is sent by [`UnavailableProcessor`].
#[async_trait]
pub trait CloudProcessor: Send + Sync {
    async fn submit(&self, audio_path: &std::path::Path, request: &JobRequest) -> Result<JobHandle, CloudError>;
    async fn status(&self, job: &JobHandle) -> Result<JobStatus, CloudError>;
    async fn result(&self, job: &JobHandle) -> Result<JobResult, CloudError>;
    /// Removes the uploaded audio. Called as soon as the result is stored.
    async fn delete(&self, job: &JobHandle) -> Result<(), CloudError>;
}

/// A processor that refuses everything and sends nothing.
pub struct UnavailableProcessor;

#[async_trait]
impl CloudProcessor for UnavailableProcessor {
    async fn submit(&self, _: &std::path::Path, _: &JobRequest) -> Result<JobHandle, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn status(&self, _: &JobHandle) -> Result<JobStatus, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn result(&self, _: &JobHandle) -> Result<JobResult, CloudError> {
        Err(CloudError::NotAvailable)
    }
    async fn delete(&self, _: &JobHandle) -> Result<(), CloudError> {
        Err(CloudError::NotAvailable)
    }
}

// --- The setting ---------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessOnSetting {
    /// What the person chose (or the default for them): device, ask, cloud or cloud_only.
    pub chosen: ProcessOn,
    /// What happens to the audio of a meeting nobody answered for: Device whenever `available`
    /// is false, and with Ask each time.
    pub effective: ProcessOn,
    /// Whether Cloud can happen at all (a service address and a token are stored).
    pub available: bool,
}

pub async fn current(pool: &SqlitePool) -> ProcessOnSetting {
    let chosen = load(pool).await;
    let available = super::run::is_configured(pool).await;
    ProcessOnSetting { chosen, effective: resolve(chosen, available), available }
}

/// Saves the choice. Ask each time and Cloud are refused until a service URL and token are
/// stored (nobody is signed in); Cloud only is accepted before that, because onboarding sets it
/// and the take then waits on the device.
pub async fn set(pool: &SqlitePool, mode: ProcessOn) -> Result<ProcessOnSetting, String> {
    if matches!(mode, ProcessOn::Ask | ProcessOn::Cloud) && !super::run::is_configured(pool).await {
        return Err(CloudError::NotSignedIn.to_string());
    }
    set_setting(pool, PROCESS_ON_KEY, mode.as_str())
        .await
        .map_err(|e| format!("Failed to save where processing happens: {e}"))?;
    Ok(current(pool).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn only_the_four_exact_words_are_modes_and_anything_else_is_device() {
        assert_eq!(ProcessOn::parse(None), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("device")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("ask")), ProcessOn::Ask);
        assert_eq!(ProcessOn::parse(Some("Cloud")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some("garbage")), ProcessOn::Device);
        assert_eq!(ProcessOn::parse(Some(" cloud ")), ProcessOn::Cloud);
        assert_eq!(ProcessOn::parse(Some("cloud_only")), ProcessOn::CloudOnly);
        assert_eq!(ProcessOn::from_word("cloud-only"), None);
        for m in [ProcessOn::Device, ProcessOn::Ask, ProcessOn::Cloud, ProcessOn::CloudOnly] {
            assert_eq!(ProcessOn::from_word(m.as_str()), Some(m), "the words are stable and round-trip");
        }
        assert_eq!(
            ["device", "ask", "cloud", "cloud_only"],
            [ProcessOn::Device, ProcessOn::Ask, ProcessOn::Cloud, ProcessOn::CloudOnly].map(ProcessOn::as_str)
        );
    }

    #[test]
    fn cloud_needs_a_connection_and_a_mode_that_wants_it() {
        assert_eq!(resolve(ProcessOn::Cloud, false), ProcessOn::Device);
        assert_eq!(resolve(ProcessOn::Cloud, true), ProcessOn::Cloud);
        assert_eq!(resolve(ProcessOn::CloudOnly, true), ProcessOn::Cloud);
        assert_eq!(resolve(ProcessOn::CloudOnly, false), ProcessOn::Device, "Cloud only with no service: the take waits on the device");
        assert_eq!(resolve(ProcessOn::Device, true), ProcessOn::Device);
        assert_eq!(resolve(ProcessOn::Ask, true), ProcessOn::Device, "Ask each time is decided per meeting");
    }

    #[test]
    fn ask_each_time_follows_the_meetings_own_answer() {
        assert_eq!(resolve_for_meeting(ProcessOn::Ask, true, Some(true)), ProcessOn::Cloud);
        assert_eq!(resolve_for_meeting(ProcessOn::Ask, true, Some(false)), ProcessOn::Device);
        assert_eq!(resolve_for_meeting(ProcessOn::Ask, true, None), ProcessOn::Device, "not asked yet: stays here");
        assert_eq!(resolve_for_meeting(ProcessOn::Ask, false, Some(true)), ProcessOn::Device, "no connection: stays here");
        assert_eq!(resolve_for_meeting(ProcessOn::Device, true, Some(true)), ProcessOn::Device, "other modes ignore the answer");
        assert_eq!(resolve_for_meeting(ProcessOn::Cloud, true, Some(false)), ProcessOn::Cloud);
        assert_eq!(resolve_for_meeting(ProcessOn::CloudOnly, true, None), ProcessOn::Cloud);
    }

    #[test]
    fn the_default_follows_onboarding_and_the_plan() {
        assert_eq!(default_mode(Some("cloud_only"), false), ProcessOn::CloudOnly);
        assert_eq!(default_mode(Some("cloud_only"), true), ProcessOn::CloudOnly);
        assert_eq!(default_mode(Some("phone"), true), ProcessOn::Ask);
        assert_eq!(default_mode(None, true), ProcessOn::Ask);
        assert_eq!(default_mode(Some("phone"), false), ProcessOn::Device);
        assert_eq!(default_mode(None, false), ProcessOn::Device);
    }

    #[test]
    fn the_watch_is_told_ask_only_while_ask_can_lead_to_cloud() {
        let s = |chosen, effective, available| ProcessOnSetting { chosen, effective, available };
        assert_eq!(watch_process_on(&s(ProcessOn::Ask, ProcessOn::Device, true)), "ask");
        assert_eq!(watch_process_on(&s(ProcessOn::Ask, ProcessOn::Device, false)), "device");
        assert_eq!(watch_process_on(&s(ProcessOn::Cloud, ProcessOn::Cloud, true)), "cloud");
        assert_eq!(watch_process_on(&s(ProcessOn::CloudOnly, ProcessOn::Device, false)), "device");
    }

    #[test]
    fn serializes_in_the_shape_the_frontend_reads() {
        let v = serde_json::to_value(ProcessOnSetting {
            chosen: ProcessOn::Cloud,
            effective: ProcessOn::Device,
            available: false,
        })
        .unwrap();
        assert_eq!(v["chosen"], "cloud");
        assert_eq!(v["effective"], "device");
        assert_eq!(v["available"], false);
        let s = serde_json::to_value(JobStatus { status: JobState::Writing, transcribed_until: 1.5 }).unwrap();
        assert_eq!(s["status"], "writing");
        assert_eq!(s["transcribedUntil"], 1.5);
    }

    #[tokio::test]
    async fn the_choice_is_stored_and_a_stored_cloud_does_not_take_effect() {
        let pool = test_pool().await;
        assert_eq!(load(&pool).await, ProcessOn::Device);
        set_setting(&pool, PROCESS_ON_KEY, "cloud").await.unwrap();
        assert_eq!(load(&pool).await, ProcessOn::Cloud);
        assert_eq!(effective(&pool).await, ProcessOn::Device);
    }

    #[tokio::test]
    async fn only_cloud_only_can_be_saved_before_signing_in() {
        let pool = test_pool().await;
        assert!(set(&pool, ProcessOn::Cloud).await.is_err());
        assert!(set(&pool, ProcessOn::Ask).await.is_err());
        assert_eq!(load(&pool).await, ProcessOn::Device, "a refused choice is not stored");
        let saved = set(&pool, ProcessOn::CloudOnly).await.unwrap();
        assert_eq!((saved.chosen, saved.effective, saved.available), (ProcessOn::CloudOnly, ProcessOn::Device, false));
        assert!(set(&pool, ProcessOn::Device).await.is_ok());
    }

    #[tokio::test]
    async fn with_nothing_stored_onboarding_and_the_plan_decide() {
        let pool = test_pool().await;
        assert_eq!(load(&pool).await, ProcessOn::Device);
        set_setting(&pool, FIRST_RUN_CHOICE_KEY, "cloud_only").await.unwrap();
        assert_eq!(load(&pool).await, ProcessOn::CloudOnly);
        set_setting(&pool, PROCESS_ON_KEY, "device").await.unwrap();
        assert_eq!(load(&pool).await, ProcessOn::Device, "a stored mode wins over the first-run choice");
        let pool = test_pool().await;
        let status = super::super::account::CloudStatus {
            signed_in: true,
            tier: Some(super::super::account::Tier { id: "3002".into(), name: "Personal Cloud".into(), words_per_period: 90000.0 }),
            ..Default::default()
        };
        set_setting(&pool, super::super::account::STATUS_CACHE_KEY, &serde_json::to_string(&status).unwrap()).await.unwrap();
        assert_eq!(load(&pool).await, ProcessOn::Ask, "once a plan exists the default is Ask each time");
    }

    async fn seed_meeting(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 't', 'x', 'x')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_meetings_answer_is_stored_on_it() {
        let pool = test_pool().await;
        seed_meeting(&pool, "m1").await;
        assert_eq!(meeting_choice(&pool, "m1").await, None);
        set_meeting_choice(&pool, "m1", true).await.unwrap();
        assert_eq!(meeting_choice(&pool, "m1").await, Some(true));
        set_meeting_choice(&pool, "m1", false).await.unwrap();
        assert_eq!(meeting_choice(&pool, "m1").await, Some(false));
        assert!(set_meeting_choice(&pool, "gone", true).await.is_err());
        assert_eq!(meeting_choice(&pool, "gone").await, None);
    }

    #[tokio::test]
    async fn the_month_counts_only_meetings_cloud_processed_since_the_first() {
        let pool = test_pool().await;
        for id in ["a", "b", "c"] {
            seed_meeting(&pool, id).await;
        }
        mark_cloud_processed(&pool, "a").await;
        mark_cloud_processed(&pool, "a").await;
        sqlx::query("UPDATE meetings SET cloud_processed_at = '2020-01-05T00:00:00+00:00' WHERE id = 'b'").execute(&pool).await.unwrap();
        assert_eq!(cloud_meetings_this_month(&pool).await, 1, "c was never sent, b is old, a counts once");
        assert_eq!(cloud_meetings_since(&pool, "2020-01-01T00:00:00+00:00").await, 2);
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-11T15:00:00+00:00").unwrap().with_timezone(&chrono::Utc);
        assert_eq!(start_of_month(now), "2026-10-01T00:00:00+00:00");
    }

    #[tokio::test]
    async fn the_unavailable_processor_sends_nothing() {
        let p = UnavailableProcessor;
        let req = JobRequest { language: "auto".into(), vocabulary: vec![], markers_ms: vec![], source: "mac".into(), summary_language: None, speaker_count: None, attendees: vec![] };
        assert_eq!(p.submit(std::path::Path::new("x.m4a"), &req).await, Err(CloudError::NotAvailable));
    }
}
