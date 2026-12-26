//! A recording made in cloud mode is recorded only (nothing is transcribed while it runs). After
//! Stop its audio goes to Skjald Cloud, and what comes back is stored exactly as the device's
//! own transcriber and outcome writer would have stored it, with the same events.
//!
//! * [`start_job`] runs the whole thing in the background for a saved meeting. It is started by
//!   `api_save_transcript` (a cloud take has no lines yet), by `api_transcribe_rest` and by
//!   `api_write_outcome` (the "Write it again" of a take that never got its transcript).
//! * It is idempotent: lines are appended through `transcribe_rest::append_scored_lines`, which
//!   drops whatever the stored transcript already covers, so a repeat never duplicates a row and
//!   never touches a line (or a correction) that exists. Speakers are given only to lines that
//!   have none (`audio::cloud_speakers`).
//! * A failure keeps the audio, stores a reason the Processing screen shows
//!   (`meetings.transcription_error`) and leaves the meeting partial, so "Transcribe the rest"
//!   runs the job again. **A cloud retry uploads the whole recording again** (unless the service
//!   still holds the first job, see below), and the reason says so.
//!
//! ## Jobs that outlive the app (the locked phone)
//! The job id is written to `cloud_jobs` the moment the service returns it ([`jobs`]), and the
//! service's copy is deleted only after the result is stored. [`resume_pending`] (at launch, when
//! the app comes to the front, after an iPhone upload finished while it was away) settles every
//! pending job: done -> stored like a live completion; failed, cancelled, gone -> the reason is
//! stored and the row cleared; still running -> watched (the Processing screen shows its reels).
//! On iOS the pending ids are handed to the native layer after every change
//! (`seams::BackgroundUploads::configure_poll`) so a push can wake the app.
//!
//! ## Cancel
//! [`cancel_job`]: a per-meeting flag that the run polls (and that aborts an upload),
//! `DELETE /v1/jobs/{id}`, the iPhone background upload stopped, the audio stays on the device and
//! the meeting is left with the reason "Cancelled" so "Transcribe the rest" works.

use super::processing::{CloudError, CloudProcessor, CloudSpeaker, JobHandle, JobRequest, JobResult, JobState, JobStatus};
use super::client::{run_to_completion, HttpCloudProcessor, STATUS_RETRY_BUDGET};
use super::seams::{self, Adopted};
use super::speakers::{self, SpeakerLine};
use super::store::{append_lines, replace_all_lines, rewrite_transcripts_json};
use crate::database::repositories::dictionary::DictionaryRepository;
use crate::database::repositories::recording_extras::RecordingExtrasRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::host::Host;
use crate::outcome::OutcomeEnv;
use crate::partial;
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use once_cell::sync::Lazy;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const RETRANSCRIPTION_PROGRESS: &str = "retranscription-progress";
pub const RETRANSCRIPTION_COMPLETE: &str = "retranscription-complete";
pub const RETRANSCRIPTION_ERROR: &str = "retranscription-error";

/// What a host adds to a cloud job.
pub trait JobHooks: Send + Sync {
    /// The transcript is stored (the Tauri app dispatches its "transcription completed" webhook).
    fn transcription_completed<'a>(&'a self, _pool: &'a SqlitePool, _meeting_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// No host work.
pub struct NoJobHooks;
impl JobHooks for NoJobHooks {}

/// What a job needs from its host: events and the outcome pipeline's hooks (`OutcomeEnv`), and
/// the transcript hook. Cheap to clone.
#[derive(Clone)]
pub struct JobEnv {
    pub outcome: OutcomeEnv,
    pub hooks: Arc<dyn JobHooks>,
}

static JOB_HOOKS: std::sync::RwLock<Option<Arc<dyn JobHooks>>> = std::sync::RwLock::new(None);

/// Registers the host's transcript hook for every job started from an `OutcomeEnv` (the outcome
/// route starts cloud jobs without a `JobEnv` of its own). `None` removes it.
pub fn set_job_hooks(hooks: Option<Arc<dyn JobHooks>>) {
    *JOB_HOOKS.write().unwrap() = hooks;
}

impl JobEnv {
    /// A job environment for `outcome`, with the hooks registered by [`set_job_hooks`].
    pub fn new(outcome: OutcomeEnv) -> JobEnv {
        let hooks = JOB_HOOKS.read().unwrap().clone().unwrap_or_else(|| Arc::new(NoJobHooks));
        JobEnv { outcome, hooks }
    }

    fn host(&self) -> &dyn Host {
        self.outcome.host.as_ref()
    }

    fn emit_failed(&self, meeting_id: &str, reason: &str) {
        self.outcome.emit_outcome_failed(meeting_id, reason);
    }
}

/// `retranscription-progress`, the payload the Processing screen reads.
pub fn emit_progress(env: &JobEnv, meeting_id: &str, stage: &str, progress: u32, message: &str) {
    env.host().emit(
        RETRANSCRIPTION_PROGRESS,
        json!({
            "meeting_id": meeting_id, "meetingId": meeting_id, "stage": stage,
            "progress_percentage": progress, "progressPercentage": progress, "message": message,
        }),
    );
}

fn emit_retranscription_error(env: &JobEnv, meeting_id: &str, error: &str) {
    env.host().emit(RETRANSCRIPTION_ERROR, json!({ "meeting_id": meeting_id, "meetingId": meeting_id, "error": error }));
}

/// Stores (or clears) the reason a meeting's transcription stopped. Best effort for callers.
pub async fn store_reason(pool: &SqlitePool, meeting_id: &str, reason: Option<&str>) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE meetings SET transcription_error = ? WHERE id = ?")
        .bind(reason)
        .bind(meeting_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// How many dictionary terms are sent with the audio.
const VOCABULARY_LIMIT: i64 = 100;

/// How often a running job is asked how far it is.
const POLL_EVERY: Duration = Duration::from_secs(3);

/// A pending job older than this is given up on (the service keeps content for 24 hours).
const PENDING_MAX_AGE_HOURS: i64 = 72;

/// Meetings whose cloud job is running in this process.
static IN_FLIGHT: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));

/// One cancel flag per meeting in flight.
static CANCEL: Lazy<Mutex<HashMap<String, Arc<AtomicBool>>>> = Lazy::new(|| Mutex::new(HashMap::new()));

pub fn is_in_flight(meeting_id: &str) -> bool {
    IN_FLIGHT.lock().map(|s| s.contains(meeting_id)).unwrap_or(false)
}

/// Asks the job running for `meeting_id` to stop. `false` when none is running here.
pub fn request_cancel(meeting_id: &str) -> bool {
    match CANCEL.lock().ok().and_then(|m| m.get(meeting_id).cloned()) {
        Some(flag) => {
            flag.store(true, Ordering::SeqCst);
            true
        }
        None => false,
    }
}

/// Removes the meeting from the in-flight set when dropped, on every exit path.
pub struct FlightGuard {
    id: String,
    cancel: Arc<AtomicBool>,
}

impl FlightGuard {
    /// `None` when a job for this meeting is already running.
    pub fn begin(meeting_id: &str) -> Option<FlightGuard> {
        let mut set = IN_FLIGHT.lock().ok()?;
        if !set.insert(meeting_id.to_string()) {
            return None;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut m) = CANCEL.lock() {
            m.insert(meeting_id.to_string(), cancel.clone());
        }
        Some(FlightGuard { id: meeting_id.to_string(), cancel })
    }

    /// Set by [`request_cancel`].
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = IN_FLIGHT.lock() {
            set.remove(&self.id);
        }
        if let Ok(mut m) = CANCEL.lock() {
            m.remove(&self.id);
        }
    }
}

// --- Pure rules -----------------------------------------------------------------------

/// Seconds of waiting per minute of audio that the Processing screen is told to expect. A guess:
/// the upload depends on the connection, which is not known here, so it is generous.
const ESTIMATE_SECONDS_PER_AUDIO_MINUTE: f64 = 12.0;
const ESTIMATE_BASE_SECONDS: f64 = 30.0;

/// How long a cloud job for `audio_seconds` of audio is expected to take (upload, transcription
/// and write-up). A guess, not a measurement.
pub fn estimate_seconds(audio_seconds: f64) -> f64 {
    ESTIMATE_BASE_SECONDS + audio_seconds.max(0.0) / 60.0 * ESTIMATE_SECONDS_PER_AUDIO_MINUTE
}

const RETRY_NOTE: &str = "The recording is saved on this device. Trying again sends the whole recording again.";

/// What a cancelled meeting says. The Processing screen's failure view shows it and offers "Transcribe the rest".
pub const CANCELLED_REASON: &str = "Cancelled. The recording is saved on this device. Trying again sends the whole recording again.";

/// A job the service no longer has (404, or 410 after its 24 hours).
pub const GONE_REASON: &str =
    "Skjald Cloud no longer has this recording's result (it keeps results for one day). The recording is saved on this device. Trying again sends the whole recording again.";

/// The upload died with the app and there is no record of it reaching the service.
pub const INTERRUPTED_REASON: &str =
    "The upload to Skjald Cloud was interrupted. The recording is saved on this device. Trying again sends the whole recording again.";

/// A pending job nobody could settle for days.
pub const EXPIRED_REASON: &str =
    "Skjald Cloud could not be reached for days, and keeps results for one day only. The recording is saved on this device. Trying again sends the whole recording again.";

/// The sentence the Processing screen shows when the cloud job failed.
pub fn failure_reason(error: &CloudError) -> String {
    match error {
        CloudError::Cancelled => CANCELLED_REASON.to_string(),
        CloudError::Service(detail) => {
            format!("Skjald Cloud could not process the recording ({}). {}", detail.trim(), RETRY_NOTE)
        }
        CloudError::NotAvailable | CloudError::NotSignedIn => {
            format!("Skjald Cloud is not connected. {}", RETRY_NOTE)
        }
        other => format!("{} {}", other, RETRY_NOTE),
    }
}

/// True when the error says nothing about the job itself, only that the service was not reached:
/// the job may well be running and a later look can still find its result.
pub fn is_unreachable(error: &CloudError) -> bool {
    matches!(error, CloudError::Service(m) if m.starts_with("Could not reach Skjald Cloud"))
}

/// True when the service says it has no such job any more (404, or 410 after its retention).
pub fn is_gone(error: &CloudError) -> bool {
    matches!(error, CloudError::JobGone)
}

/// What `api_write_outcome` does for a meeting in cloud mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteRoute {
    /// The cloud job is running (or waiting for its result) and will write the outcome with the transcript.
    AlreadyRunning,
    /// There is audio and no transcript at all (a take that was only recorded): run the cloud job.
    CloudJob,
    /// There is a transcript and Cloud is connected: `POST /v1/outcomes` writes it again from the text.
    CloudRewrite,
    /// Use the model on this device on the stored transcript.
    Local,
}

/// Decides how an outcome request is served. `cloud` means Cloud is chosen and connected;
/// `pending` that a sent job has not been settled yet. Only a meeting with no lines at all starts a
/// job: a meeting that has a transcript (even a scrubbed one, after an erasure) must never upload
/// its audio again by way of this route, it is written again from the text.
pub fn route_write(in_flight: bool, pending: bool, cloud: bool, line_count: i64, has_audio: bool) -> WriteRoute {
    if in_flight || pending {
        WriteRoute::AlreadyRunning
    } else if cloud && line_count == 0 && has_audio {
        WriteRoute::CloudJob
    } else if cloud && line_count > 0 {
        WriteRoute::CloudRewrite
    } else {
        WriteRoute::Local
    }
}

/// The language for the job: a concrete code, or `None` for detection.
fn language_for_job(preference: Option<String>) -> Option<String> {
    preference.filter(|l| !l.is_empty() && l != "auto" && l != "auto-translate")
}

fn device_source(watch: bool) -> &'static str {
    if watch {
        "watch"
    } else if cfg!(target_os = "ios") {
        "iphone"
    } else {
        "mac"
    }
}

// --- Pending jobs ---------------------------------------------------------------------

/// The `cloud_jobs` table: one row per meeting whose audio was sent and whose result is not stored yet.
pub mod pending {
    use sqlx::SqlitePool;

    #[derive(Debug, Clone, PartialEq)]
    pub struct Pending {
        pub meeting_id: String,
        /// `None` while the audio is still going up.
        pub job_id: Option<String>,
        pub audio_path: Option<String>,
        pub created_at: String,
    }

    type Row = (String, Option<String>, Option<String>, String);

    fn pending(r: Row) -> Pending {
        Pending { meeting_id: r.0, job_id: r.1, audio_path: r.2, created_at: r.3 }
    }

    /// A new upload for the meeting (replaces whatever row it had).
    pub async fn begin(pool: &SqlitePool, meeting_id: &str, audio_path: &str) -> Result<(), sqlx::Error> {
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query("INSERT OR REPLACE INTO cloud_jobs (meeting_id, job_id, audio_path, created_at, updated_at) VALUES (?, NULL, ?, ?, ?)")
            .bind(meeting_id)
            .bind(audio_path)
            .bind(&now)
            .bind(&now)
            .execute(pool)
            .await?;
        Ok(())
    }

    /// The service accepted the audio and returned this id.
    pub async fn set_job_id(pool: &SqlitePool, meeting_id: &str, job_id: &str) -> Result<(), sqlx::Error> {
        // The service has the audio: the take no longer waits for Cloud (`cloud::waiting`).
        super::super::waiting::clear(pool, meeting_id).await;
        let now = chrono::Utc::now().to_rfc3339();
        let done = sqlx::query("UPDATE cloud_jobs SET job_id = ?, updated_at = ? WHERE meeting_id = ?")
            .bind(job_id)
            .bind(&now)
            .bind(meeting_id)
            .execute(pool)
            .await?;
        if done.rows_affected() == 0 {
            sqlx::query("INSERT INTO cloud_jobs (meeting_id, job_id, audio_path, created_at, updated_at) VALUES (?, ?, NULL, ?, ?)")
                .bind(meeting_id)
                .bind(job_id)
                .bind(&now)
                .bind(&now)
                .execute(pool)
                .await?;
        }
        Ok(())
    }

    pub async fn get(pool: &SqlitePool, meeting_id: &str) -> Option<Pending> {
        sqlx::query_as::<_, Row>("SELECT meeting_id, job_id, audio_path, created_at FROM cloud_jobs WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .map(pending)
    }

    pub async fn list(pool: &SqlitePool) -> Vec<Pending> {
        sqlx::query_as::<_, Row>("SELECT meeting_id, job_id, audio_path, created_at FROM cloud_jobs ORDER BY created_at")
            .fetch_all(pool)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(pending)
            .collect()
    }

    pub async fn clear(pool: &SqlitePool, meeting_id: &str) {
        let _ = sqlx::query("DELETE FROM cloud_jobs WHERE meeting_id = ?").bind(meeting_id).execute(pool).await;
    }

    /// The ids the service holds for this device.
    pub async fn job_ids(pool: &SqlitePool) -> Vec<String> {
        list(pool).await.into_iter().filter_map(|j| j.job_id).collect()
    }

    /// Whether a job that was sent (it has an id) waits to be settled.
    pub async fn has_sent_job(pool: &SqlitePool, meeting_id: &str) -> bool {
        get(pool, meeting_id).await.map_or(false, |j| j.job_id.is_some())
    }
}

/// Tells the native layer which jobs are pending so a push (or a background task) can look at
/// them while the app is away. iOS only; on the Mac the app is the poller.
async fn sync_background_poll(pool: &SqlitePool) {
    let Some(uploads) = seams::background_uploads() else { return };
    if let Some((url, token)) = super::run::connection(pool).await {
        let ids = pending::job_ids(pool).await;
        uploads.configure_poll(url, token, ids);
    }
}

// --- Running a job --------------------------------------------------------------------

/// What goes up with the audio.
pub struct JobInput<'a> {
    pub audio_path: &'a Path,
    pub language: Option<&'a str>,
    pub watch: bool,
    pub summary_language: Option<String>,
    pub vocabulary: Vec<String>,
    pub markers_ms: Vec<u64>,
    /// How many people the person said were in the room; None lets the service work it out.
    pub speaker_count: Option<u32>,
}

/// The job request: the language to transcribe in, the meeting's summary language (`summaryLanguage`
/// on the wire; absent lets the model follow the transcript), vocabulary, markers, and the person's
/// expected speaker count (`speakerCount`; absent lets the service work it out).
pub fn build_job_request(input: &JobInput<'_>) -> JobRequest {
    JobRequest {
        language: input.language.filter(|l| !l.is_empty()).unwrap_or("auto").to_string(),
        vocabulary: input.vocabulary.clone(),
        markers_ms: input.markers_ms.clone(),
        source: device_source(input.watch).to_string(),
        summary_language: input.summary_language.clone().filter(|l| !l.trim().is_empty()),
        speaker_count: input.speaker_count,
    }
}

/// How many people the person said were in the meeting, if the row still has it.
pub async fn expected_speaker_count(pool: &SqlitePool, meeting_id: &str) -> Option<u32> {
    sqlx::query_scalar::<_, Option<i64>>("SELECT expected_speaker_count FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
}

/// The `speakerCount` a job carries: the person's number, else (Auto) the calendar event's
/// invitees plus one. The service reads it as a cap on the voices kept, never a target, so a
/// meeting nobody linked to an event goes up with none, as before.
pub async fn speaker_count_for_job(pool: &SqlitePool, meeting_id: &str) -> Option<u32> {
    let chosen = expected_speaker_count(pool, meeting_id).await;
    if chosen.is_some() {
        return chosen;
    }
    let invitees = crate::database::repositories::recording_extras::CalendarEventLink::invitee_count(pool, meeting_id).await;
    crate::engines::diarization::speaker_cap_from_invitees(None, invitees).and_then(|c| u32::try_from(c).ok())
}

/// What a finished job gives back, in the shapes the app stores.
#[derive(Debug, Clone)]
pub struct JobOutput {
    /// `(text, start_ms, end_ms)`.
    pub lines: Vec<(String, f64, f64)>,
    /// Who said each line, in seconds (cloud labels `S1`...).
    pub speaker_lines: Vec<SpeakerLine>,
    pub speakers: Vec<CloudSpeaker>,
    pub duration_seconds: f64,
    pub outcome: Value,
}

impl JobOutput {
    pub fn from_result(result: JobResult, audio_seconds: f64) -> JobOutput {
        let last_end = result.transcript.iter().map(|l| l.end).fold(0.0, f64::max);
        JobOutput {
            lines: super::run::lines_to_tuples(&result.transcript),
            speaker_lines: speakers::speaker_lines(&result.transcript),
            speakers: result.speakers,
            duration_seconds: if audio_seconds > 0.0 { audio_seconds } else { last_end },
            outcome: result.outcome,
        }
    }
}

/// Wraps a processor to keep the job id (so the job can be settled after the app was away) and to
/// hold back the service's copy until the result is stored: `delete` does nothing here except when
/// the person cancelled. The caller deletes it (`release`) after storing.
struct Persisting<'a, P: ?Sized> {
    inner: &'a P,
    store: Option<(&'a SqlitePool, &'a str)>,
    cancelled: Cancelled,
}

/// "Has the person cancelled?", polled between status checks.
pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// A [`Cancelled`] that reads a flag.
pub fn flag_cancelled(flag: &Arc<AtomicBool>) -> Cancelled {
    let flag = flag.clone();
    Arc::new(move || flag.load(Ordering::SeqCst))
}

#[async_trait]
impl<P: CloudProcessor + ?Sized> CloudProcessor for Persisting<'_, P> {
    async fn submit(&self, audio_path: &Path, request: &JobRequest) -> Result<JobHandle, CloudError> {
        let handle = self.inner.submit(audio_path, request).await?;
        if let Some((pool, meeting_id)) = self.store {
            if let Err(e) = pending::set_job_id(pool, meeting_id, &handle.job_id).await {
                log::warn!("Could not remember the cloud job of {meeting_id}: {e}");
            }
            sync_background_poll(pool).await;
        }
        Ok(handle)
    }

    async fn status(&self, job: &JobHandle) -> Result<JobStatus, CloudError> {
        self.inner.status(job).await
    }

    async fn result(&self, job: &JobHandle) -> Result<JobResult, CloudError> {
        self.inner.result(job).await
    }

    async fn delete(&self, job: &JobHandle) -> Result<(), CloudError> {
        if self.store.is_some() && !(self.cancelled)() {
            return Ok(());
        }
        self.inner.delete(job).await
    }
}

/// Uploads, waits (`cancelled` is polled between status checks) and returns what came back. With
/// `persist` the job id is stored as soon as it is known and the service keeps the job until
/// [`release`].
pub async fn run_job<P: CloudProcessor + ?Sized>(
    processor: &P,
    input: &JobInput<'_>,
    persist: Option<(&SqlitePool, &str)>,
    cancelled: Cancelled,
    poll_every: Duration,
    mut progress: impl FnMut(f64, f64) + Send,
) -> Result<JobOutput, CloudError> {
    let audio_seconds = partial::probe_audio_duration(input.audio_path).unwrap_or(0.0);
    let request = build_job_request(input);
    let wrapped = Persisting { inner: processor, store: persist, cancelled: cancelled.clone() };
    let flag = cancelled.clone();
    let result = run_to_completion(
        &wrapped,
        input.audio_path,
        &request,
        poll_every,
        |s: &JobStatus| progress(s.transcribed_until, audio_seconds),
        move || flag(),
    )
    .await?;
    Ok(JobOutput::from_result(result, audio_seconds))
}

/// The result is stored: take the job off the service and forget it here.
async fn release<P: CloudProcessor + ?Sized>(pool: &SqlitePool, processor: &P, meeting_id: &str) {
    if let Some(job_id) = pending::get(pool, meeting_id).await.and_then(|j| j.job_id) {
        let _ = processor.delete(&JobHandle { job_id }).await;
    }
    pending::clear(pool, meeting_id).await;
    sync_background_poll(pool).await;
}

/// The person cancelled: stop the service's work and the phone's upload, forget the job.
async fn cancel_cleanup<P: CloudProcessor + ?Sized>(pool: &SqlitePool, processor: &P, meeting_id: &str) {
    if let Some(row) = pending::get(pool, meeting_id).await {
        if let Some(job_id) = row.job_id {
            let _ = processor.delete(&JobHandle { job_id }).await;
        }
        if let (Some(path), Some(uploads)) = (row.audio_path, seams::background_uploads()) {
            uploads.cancel_upload(&path).await;
        }
    }
    pending::clear(pool, meeting_id).await;
    sync_background_poll(pool).await;
}

/// The job failed before a result: forget the row, unless the service was only unreachable (the
/// job may still finish; a later look settles it).
async fn settle_failure(pool: &SqlitePool, meeting_id: &str, error: &CloudError) {
    let keep = is_unreachable(error) && pending::has_sent_job(pool, meeting_id).await;
    if !keep {
        pending::clear(pool, meeting_id).await;
        sync_background_poll(pool).await;
    }
}

// --- Storing a result -----------------------------------------------------------------

/// Stores the lines (never twice), gives the speakerless lines their speakers and refreshes the
/// files on disk. Returns how many lines were new.
pub async fn store_lines_and_speakers(
    pool: &SqlitePool,
    remember_voices: bool,
    meeting_id: &str,
    folder: &Path,
    covered_until: f64,
    out: &JobOutput,
) -> Result<usize, String> {
    let appended = append_lines(pool, meeting_id, covered_until, out.duration_seconds, out.lines.clone()).await?;
    match speakers::apply(pool, remember_voices, meeting_id, &out.speaker_lines, &out.speakers).await {
        Ok(a) => log::info!("Cloud speakers for {}: {} lines, {} known voices, {} new", meeting_id, a.assigned, a.matched, a.created),
        // The transcript is more than the speakers: a failure here is not the job's failure.
        Err(e) => log::warn!("Could not store the cloud speakers for {}: {}", meeting_id, e),
    }
    rewrite_transcripts_json(pool, meeting_id, folder).await;
    crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    Ok(appended)
}

/// Whether any line of the meeting has a speaker. A failed read says yes, so a host never holds back on a guess.
pub async fn meeting_has_speakers(pool: &SqlitePool, meeting_id: &str) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM transcripts WHERE meeting_id = ? AND speaker_id IS NOT NULL)")
        .bind(meeting_id)
        .fetch_one(pool)
        .await
        .unwrap_or(true)
}

/// Stores what the job gave: transcript, speakers, then the outcome. `Err` carries the reason and
/// whether the transcript was saved before it failed.
async fn finish(
    env: &JobEnv,
    pool: &SqlitePool,
    meeting_id: &str,
    folder: &Path,
    covered_until: f64,
    out: &JobOutput,
    language: Option<&str>,
) -> Result<(), (String, bool)> {
    emit_progress(env, meeting_id, "saving", 80, "Saving transcripts...");
    let remember = crate::settings::store::remember_voices(&env.host().app_data_dir());
    let lines = store_lines_and_speakers(pool, remember, meeting_id, folder, covered_until, out)
        .await
        .map_err(|e| (e, false))?;
    emit_progress(env, meeting_id, "complete", 100, "Transcription complete");
    env.host().emit(
        RETRANSCRIPTION_COMPLETE,
        json!({
            "meeting_id": meeting_id, "meetingId": meeting_id, "segments_count": lines,
            "duration_seconds": out.duration_seconds, "language": language, "mode": "rest",
        }),
    );
    // Diarization is part of "the transcription" to an integration: it is done now (deduped per meeting).
    env.hooks.transcription_completed(pool, meeting_id).await;
    // Stores the outcome and announces it (`outcome-written`); a failure announces itself.
    super::run::store_outcome(&env.outcome, pool, meeting_id, &out.outcome).await.map_err(|e| (e, true))
}

/// Stores the reason on the meeting and fails its pending outcome attempt. No events.
pub async fn mark_failed(pool: &SqlitePool, meeting_id: &str, reason: &str) {
    let _ = store_reason(pool, meeting_id, Some(reason)).await;
    if let Ok(Some(p)) = SummaryProcessesRepository::get_summary_data(pool, meeting_id).await {
        if p.status.eq_ignore_ascii_case("pending") {
            if let Some(started) = p.start_time {
                let _ = SummaryProcessesRepository::update_process_failed(pool, meeting_id, started, reason).await;
            }
        }
    }
}

/// [`mark_failed`] and tell the Processing screen.
async fn fail_meeting(env: &JobEnv, pool: &SqlitePool, meeting_id: &str, reason: &str) {
    mark_failed(pool, meeting_id, reason).await;
    env.emit_failed(meeting_id, reason);
    emit_retranscription_error(env, meeting_id, reason);
}

// --- Starting -------------------------------------------------------------------------

async fn is_watch(pool: &SqlitePool, meeting_id: &str) -> bool {
    sqlx::query_as::<_, (String,)>("SELECT source FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map_or(false, |(s,)| s == "watch")
}

/// Whether a freshly saved meeting should go to the cloud: Cloud is chosen and connected, there
/// is audio, the transcript does not cover it, and no job is running.
pub async fn should_start_after_save(pool: &SqlitePool, meeting_id: &str) -> bool {
    if is_in_flight(meeting_id) || super::run::processor_for_meeting(pool, meeting_id).await.is_none() {
        return false;
    }
    partial::load_coverage(pool, meeting_id).await.map_or(false, |c| c.partial && c.folder.is_some())
}

/// Starts the cloud job for a saved meeting in the background. `Ok(false)` when one is already
/// running. By the time this returns the meeting reads as "being processed" (a pending outcome
/// row, `is_in_flight`), so the Processing screen shows its reels instead of a failure. A job the
/// service already holds for this meeting is waited for instead of uploading the audio again.
pub async fn start_job(
    env: &JobEnv,
    pool: &SqlitePool,
    meeting_id: &str,
    summary_language: Option<String>,
    // The language the person picked for this run; None follows the preference.
    language: Option<String>,
) -> Result<bool, String> {
    let pool = pool.clone();
    let processor = super::run::processor_for_meeting(&pool, meeting_id)
        .await
        .ok_or_else(|| "Skjald Cloud is not connected.".to_string())?;
    let coverage = partial::load_coverage(&pool, meeting_id).await?;
    let folder = coverage.folder.clone().ok_or_else(|| "This session has no saved audio.".to_string())?;
    let audio_path = crate::audio_files::find_audio_file(&folder).map_err(|_| "This session has no saved audio.".to_string())?;
    let Some(guard) = FlightGuard::begin(meeting_id) else { return Ok(false) };

    let started_at = chrono::Utc::now();
    SummaryProcessesRepository::create_or_reset_process(&pool, meeting_id, started_at)
        .await
        .map_err(|e| format!("Could not start the outcome: {e}"))?;
    let _ = store_reason(&pool, meeting_id, None).await;

    // Sent before and not settled: wait for that job, never send the same recording twice.
    if let Some(job_id) = pending::get(&pool, meeting_id).await.and_then(|j| j.job_id) {
        let env = env.clone();
        let meeting_id = meeting_id.to_string();
        tokio::spawn(async move { attach_loop(&env, &pool, &meeting_id, job_id, guard).await });
        return Ok(true);
    }
    pending::begin(&pool, meeting_id, &audio_path.to_string_lossy()).await.map_err(|e| format!("Could not start the job: {e}"))?;
    // The audio goes up from here on. The mark is written before the service answers, so a failed or
    // cancelled upload still tells the Session tag that Cloud had a hand in the meeting.
    super::processing::mark_cloud_upload_started(&pool, meeting_id).await;

    let env = env.clone();
    let meeting_id = meeting_id.to_string();
    tokio::spawn(async move {
        let cancel = guard.cancel_flag();
        let _guard = guard;
        let outcome = tokio::select! {
            r = run(&env, &pool, &processor, &meeting_id, &folder, &audio_path, coverage.transcribed_until, summary_language, language, cancel.clone()) => r,
            _ = wait_for_cancel(cancel.clone()) => Err((CANCELLED_REASON.to_string(), false)),
        };
        if let Err((reason, transcript_saved)) = outcome {
            let cancelled = cancel.load(Ordering::SeqCst);
            let reason = if cancelled { CANCELLED_REASON.to_string() } else { reason };
            if cancelled {
                cancel_cleanup(&pool, &processor, &meeting_id).await;
            }
            log::warn!("Cloud processing of {} failed: {}", meeting_id, reason);
            // Waiting for Cloud is not a failure: no failed outcome, no error event (`cloud::waiting`).
            if !transcript_saved && !cancelled && super::waiting::is_waiting(&pool, &meeting_id).await {
                return;
            }
            if !transcript_saved {
                let _ = store_reason(&pool, &meeting_id, Some(&reason)).await;
            }
            let _ = SummaryProcessesRepository::update_process_failed(&pool, &meeting_id, started_at, &reason).await;
            env.emit_failed(&meeting_id, &reason);
            if !transcript_saved {
                emit_retranscription_error(&env, &meeting_id, &reason);
            }
        }
    });
    Ok(true)
}

/// "Transcribe again" in the cloud: sends the whole recording, then replaces the transcript (corrections
/// follow the lines that still fit) and writes a fresh outcome. Unlike [`start_job`] it keeps no
/// `cloud_jobs` row, so a job the app was away for is not resumed as "the rest" and appended; and a
/// failure leaves the old transcript and outcome as they were. `Ok(false)` when a job is running.
pub async fn start_retranscribe(
    env: &JobEnv,
    pool: &SqlitePool,
    meeting_id: &str,
    language: Option<String>,
) -> Result<bool, String> {
    let pool = pool.clone();
    let processor = super::run::processor_for_meeting(&pool, meeting_id)
        .await
        .ok_or_else(|| "Skjald Cloud is not connected.".to_string())?;
    let coverage = partial::load_coverage(&pool, meeting_id).await?;
    let folder = coverage.folder.clone().ok_or_else(|| "This session has no saved audio.".to_string())?;
    let audio_path = crate::audio_files::find_audio_file(&folder).map_err(|_| "This session has no saved audio.".to_string())?;
    let Some(guard) = FlightGuard::begin(meeting_id) else { return Ok(false) };

    let started_at = chrono::Utc::now();
    SummaryProcessesRepository::create_or_reset_process(&pool, meeting_id, started_at)
        .await
        .map_err(|e| format!("Could not start the outcome: {e}"))?;
    // The whole recording goes up from here on, and it keeps no `cloud_jobs` row: the mark is what
    // tells the Session tag that Cloud had a hand in the meeting if this run fails.
    super::processing::mark_cloud_upload_started(&pool, meeting_id).await;

    let env = env.clone();
    let meeting_id = meeting_id.to_string();
    tokio::spawn(async move {
        let cancel = guard.cancel_flag();
        let _guard = guard;
        let outcome = tokio::select! {
            r = run_retranscribe(&env, &pool, &processor, &meeting_id, &folder, &audio_path, language, cancel.clone()) => r,
            _ = wait_for_cancel(cancel.clone()) => Err(CANCELLED_REASON.to_string()),
        };
        if let Err(reason) = outcome {
            let reason = if cancel.load(Ordering::SeqCst) { CANCELLED_REASON.to_string() } else { reason };
            log::warn!("Cloud retranscription of {} failed: {}", meeting_id, reason);
            // The old transcript is still there, so the meeting is not marked failed; only this run is.
            let _ = SummaryProcessesRepository::update_process_failed(&pool, &meeting_id, started_at, &reason).await;
            env.emit_failed(&meeting_id, &reason);
            emit_retranscription_error(&env, &meeting_id, &reason);
        }
    });
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
async fn run_retranscribe(
    env: &JobEnv,
    pool: &SqlitePool,
    processor: &HttpCloudProcessor,
    meeting_id: &str,
    folder: &Path,
    audio_path: &Path,
    language: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    emit_progress(env, meeting_id, "transcribing", 10, "Sending the audio to Skjald Cloud...");
    let vocabulary = DictionaryRepository::top_terms(pool, VOCABULARY_LIMIT).await.unwrap_or_default();
    let language = language_for_job(language.or_else(seams::language_preference));
    let watch = is_watch(pool, meeting_id).await;
    let input = JobInput {
        audio_path,
        language: language.as_deref(),
        watch,
        summary_language: None,
        vocabulary,
        markers_ms: Vec::new(),
        speaker_count: speaker_count_for_job(pool, meeting_id).await,
    };
    let progress_env = env.clone();
    let progress_id = meeting_id.to_string();
    let out = run_job(processor, &input, None, flag_cancelled(&cancel), POLL_EVERY, move |done, total| {
        let pct = if total > 0.0 { 10 + ((done / total).min(1.0) * 70.0) as u32 } else { 10 };
        emit_progress(&progress_env, &progress_id, "transcribing", pct, "Skjald Cloud is writing it up...");
    })
    .await
    .map_err(|e| failure_reason(&e))?;
    if out.lines.is_empty() {
        return Err("No speech detected in audio file".to_string());
    }

    emit_progress(env, meeting_id, "saving", 80, "Saving transcripts...");
    let count = replace_all_lines(pool, meeting_id, out.duration_seconds, out.lines.clone()).await?;
    let remember = crate::settings::store::remember_voices(&env.host().app_data_dir());
    // The new lines have no speakers yet: the cloud's voices, matched with the prints on this device.
    if let Err(e) = speakers::apply(pool, remember, meeting_id, &out.speaker_lines, &out.speakers).await {
        log::warn!("Could not store the cloud speakers for {}: {}", meeting_id, e);
    }
    rewrite_transcripts_json(pool, meeting_id, folder).await;
    crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    emit_progress(env, meeting_id, "complete", 100, "Transcription complete");
    env.host().emit(
        RETRANSCRIPTION_COMPLETE,
        json!({
            "meeting_id": meeting_id, "meetingId": meeting_id, "segments_count": count,
            "duration_seconds": out.duration_seconds, "language": language, "mode": "full",
        }),
    );
    env.hooks.transcription_completed(pool, meeting_id).await;
    super::run::store_outcome(&env.outcome, pool, meeting_id, &out.outcome).await
}

async fn wait_for_cancel(flag: Arc<AtomicBool>) {
    while !flag.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// Upload, wait, store the transcript and speakers, store the outcome. `Err` carries the reason to
/// show and whether the transcript was saved before it failed; for an upload or service failure the
/// reason has already been stored on the meeting.
#[allow(clippy::too_many_arguments)]
async fn run(
    env: &JobEnv,
    pool: &SqlitePool,
    processor: &HttpCloudProcessor,
    meeting_id: &str,
    folder: &Path,
    audio_path: &Path,
    transcribed_until: Option<f64>,
    summary_language: Option<String>,
    language: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<(), (String, bool)> {
    emit_progress(env, meeting_id, "transcribing", 10, "Sending the audio to Skjald Cloud...");
    let vocabulary = DictionaryRepository::top_terms(pool, VOCABULARY_LIMIT).await.unwrap_or_default();
    let markers_ms: Vec<u64> = RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map(|e| e.markers.iter().map(|m| (m.t.max(0.0) * 1000.0) as u64).collect())
        .unwrap_or_default();
    let language = language_for_job(language.or_else(seams::language_preference));
    let watch = is_watch(pool, meeting_id).await;
    let input = JobInput {
        audio_path,
        language: language.as_deref(),
        watch,
        summary_language,
        vocabulary,
        markers_ms,
        speaker_count: speaker_count_for_job(pool, meeting_id).await,
    };

    let progress_env = env.clone();
    let progress_id = meeting_id.to_string();
    let out = run_job(processor, &input, Some((pool, meeting_id)), flag_cancelled(&cancel), POLL_EVERY, move |done, total| {
        let pct = if total > 0.0 { 10 + ((done / total).min(1.0) * 70.0) as u32 } else { 10 };
        emit_progress(&progress_env, &progress_id, "transcribing", pct, "Skjald Cloud is writing it up...");
    })
    .await;
    let out = match out {
        Ok(out) => out,
        Err(e) => {
            let reason = failure_reason(&e);
            settle_failure(pool, meeting_id, &e).await;
            // A take that never reached the service waits and is retried (`cloud::waiting`); it is not failed.
            if super::waiting::record_failure(pool, meeting_id, &e).await {
                return Err((reason, false));
            }
            let _ = store_reason(pool, meeting_id, Some(&reason)).await;
            return Err((reason, false));
        }
    };

    let stored = finish(env, pool, meeting_id, folder, transcribed_until.unwrap_or(0.0), &out, language.as_deref()).await;
    // Stored (or failed on our side): the service's copy has done its job.
    release(pool, processor, meeting_id).await;
    stored
}

// --- Settling a job the service holds -------------------------------------------------

/// What the service says about a job.
#[derive(Debug)]
pub enum Resolution {
    Running(JobStatus),
    Done(Box<JobResult>),
    /// Failed or cancelled: the sentence to show.
    Failed(String),
    /// The service no longer has it.
    Gone,
}

/// Asks the service about a job. `Err` is only "could not find out" (offline, signed out...): the
/// job's fate is unknown and it must be kept.
pub async fn resolve_job<P: CloudProcessor + ?Sized>(processor: &P, job: &JobHandle) -> Result<Resolution, CloudError> {
    let status = match processor.status(job).await {
        Ok(s) => s,
        Err(e) if is_gone(&e) => return Ok(Resolution::Gone),
        Err(e) => return Err(e),
    };
    match status.status {
        JobState::Done => match processor.result(job).await {
            Ok(r) => Ok(Resolution::Done(Box::new(r))),
            Err(e) if is_gone(&e) => Ok(Resolution::Gone),
            Err(e) => Err(e),
        },
        JobState::Failed => {
            let error = match processor.result(job).await {
                Err(e) if is_gone(&e) => return Ok(Resolution::Gone),
                Err(e) => e,
                Ok(_) => CloudError::Service("The write-up failed".into()),
            };
            Ok(Resolution::Failed(failure_reason(&error)))
        }
        JobState::Cancelled => Ok(Resolution::Failed(CANCELLED_REASON.to_string())),
        JobState::Queued | JobState::Transcribing | JobState::Writing => Ok(Resolution::Running(status)),
    }
}

enum Settled {
    Running(JobStatus),
    Finished,
    Failed,
    /// Could not find out; the job is kept.
    Unknown(CloudError),
}

/// One look at a pending job, and everything that follows from its answer. The caller holds the
/// meeting's [`FlightGuard`].
async fn settle_job(env: &JobEnv, pool: &SqlitePool, processor: &HttpCloudProcessor, meeting_id: &str, job_id: &str) -> Settled {
    let handle = JobHandle { job_id: job_id.to_string() };
    match resolve_job(processor, &handle).await {
        Ok(Resolution::Running(status)) => Settled::Running(status),
        Ok(Resolution::Done(result)) => {
            let coverage = match partial::load_coverage(pool, meeting_id).await {
                Ok(c) => c,
                Err(e) => {
                    // The meeting is gone: nothing to store.
                    log::warn!("Cloud job {job_id} finished for a meeting that is gone ({e})");
                    release(pool, processor, meeting_id).await;
                    return Settled::Failed;
                }
            };
            let Some(folder) = coverage.folder.clone() else {
                fail_meeting(env, pool, meeting_id, "This session has no saved folder to store the transcript in.").await;
                release(pool, processor, meeting_id).await;
                return Settled::Failed;
            };
            let out = JobOutput::from_result(*result, coverage.audio_duration.unwrap_or(0.0));
            let stored = finish(env, pool, meeting_id, &folder, coverage.transcribed_until.unwrap_or(0.0), &out, None).await;
            release(pool, processor, meeting_id).await;
            match stored {
                Ok(()) => Settled::Finished,
                Err((reason, saved)) => {
                    // A failed outcome announced itself; a transcript that did not save did not.
                    if !saved {
                        fail_meeting(env, pool, meeting_id, &reason).await;
                    }
                    Settled::Failed
                }
            }
        }
        Ok(Resolution::Failed(reason)) => {
            fail_meeting(env, pool, meeting_id, &reason).await;
            pending::clear(pool, meeting_id).await;
            sync_background_poll(pool).await;
            Settled::Failed
        }
        Ok(Resolution::Gone) => {
            fail_meeting(env, pool, meeting_id, GONE_REASON).await;
            pending::clear(pool, meeting_id).await;
            sync_background_poll(pool).await;
            Settled::Failed
        }
        Err(e) => Settled::Unknown(e),
    }
}

/// Watches a sent job until it is settled, with the meeting shown as "being processed". Gives up
/// (keeping the job) after `STATUS_RETRY_BUDGET` of not reaching the service.
async fn attach_loop(env: &JobEnv, pool: &SqlitePool, meeting_id: &str, job_id: String, guard: FlightGuard) {
    let cancel = guard.cancel_flag();
    let _guard = guard;
    let mut failing_since: Option<std::time::Instant> = None;
    loop {
        if cancel.load(Ordering::SeqCst) {
            if let Some(p) = super::run::processor_for_meeting(pool, meeting_id).await {
                cancel_cleanup(pool, &p, meeting_id).await;
            } else {
                pending::clear(pool, meeting_id).await;
            }
            fail_meeting(env, pool, meeting_id, CANCELLED_REASON).await;
            return;
        }
        let Some(processor) = super::run::processor_for_meeting(pool, meeting_id).await else { return };
        match settle_job(env, pool, &processor, meeting_id, &job_id).await {
            Settled::Running(status) => {
                failing_since = None;
                emit_progress(env, meeting_id, "transcribing", 40, "Skjald Cloud is writing it up...");
                log::debug!("Cloud job {job_id} for {meeting_id}: {:?}, {:.0} s", status.status, status.transcribed_until);
            }
            Settled::Finished | Settled::Failed => return,
            Settled::Unknown(e) => {
                if failing_since.get_or_insert_with(std::time::Instant::now).elapsed() >= STATUS_RETRY_BUDGET || !is_unreachable(&e) {
                    fail_meeting(env, pool, meeting_id, &failure_reason(&e)).await;
                    return;
                }
            }
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
}

/// What [`resume_pending`] found.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResumeReport {
    pub pending: usize,
    pub finished: usize,
    pub failed: usize,
    pub still_running: usize,
}

static RESUMING: AtomicBool = AtomicBool::new(false);

/// Settles every pending job (see the module docs). Called at launch, when the app returns to the
/// front, and after an iPhone upload finished while the app was away. Safe to call often.
pub async fn resume_pending(env: &JobEnv, pool: &SqlitePool) -> ResumeReport {
    let mut report = ResumeReport::default();
    let pool = pool.clone();
    if RESUMING.swap(true, Ordering::SeqCst) {
        return report;
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            RESUMING.store(false, Ordering::SeqCst);
        }
    }
    let _reset = Reset;

    let rows = pending::list(&pool).await;
    report.pending = rows.len();
    for row in rows {
        if is_in_flight(&row.meeting_id) {
            continue;
        }
        if age_hours(&row.created_at) > PENDING_MAX_AGE_HOURS {
            fail_meeting(env, &pool, &row.meeting_id, EXPIRED_REASON).await;
            pending::clear(&pool, &row.meeting_id).await;
            report.failed += 1;
            continue;
        }
        let Some(processor) = super::run::processor_for_meeting(&pool, &row.meeting_id).await else {
            log::info!("Cloud jobs are waiting, but Skjald Cloud is not connected");
            break;
        };
        let Some(guard) = FlightGuard::begin(&row.meeting_id) else { continue };
        let job_id = match row.job_id.clone() {
            Some(id) => id,
            None => match adopt_upload(&row).await {
                Adopted::Job(id) => {
                    let _ = pending::set_job_id(&pool, &row.meeting_id, &id).await;
                    sync_background_poll(&pool).await;
                    id
                }
                Adopted::Failed(error) => {
                    fail_meeting(env, &pool, &row.meeting_id, &failure_reason(&error)).await;
                    pending::clear(&pool, &row.meeting_id).await;
                    report.failed += 1;
                    continue;
                }
                Adopted::StillUploading => {
                    report.still_running += 1;
                    continue;
                }
                Adopted::Lost => {
                    fail_meeting(env, &pool, &row.meeting_id, INTERRUPTED_REASON).await;
                    pending::clear(&pool, &row.meeting_id).await;
                    sync_background_poll(&pool).await;
                    report.failed += 1;
                    continue;
                }
            },
        };
        match settle_job(env, &pool, &processor, &row.meeting_id, &job_id).await {
            Settled::Finished => report.finished += 1,
            Settled::Failed => report.failed += 1,
            Settled::Unknown(e) => log::info!("Cloud job {job_id} could not be checked yet: {e}"),
            Settled::Running(_) => {
                report.still_running += 1;
                // Show it as being processed and watch it until it is done.
                let _ = SummaryProcessesRepository::create_or_reset_process(&pool, &row.meeting_id, chrono::Utc::now()).await;
                let (env2, pool2, meeting_id) = (env.clone(), pool.clone(), row.meeting_id.clone());
                tokio::spawn(async move { attach_loop(&env2, &pool2, &meeting_id, job_id, guard).await });
            }
        }
    }
    report
}

fn age_hours(created_at: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(created_at).map(|t| (chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_hours()).unwrap_or(0)
}

async fn adopt_upload(row: &pending::Pending) -> Adopted {
    let Some(key) = row.audio_path.as_deref() else { return Adopted::Lost };
    match seams::background_uploads() {
        Some(uploads) => uploads.adopt_upload(key).await,
        // A Mac upload runs inside the app: if the app is gone, so is the upload.
        None => Adopted::Lost,
    }
}

// --- Rewriting the outcome ------------------------------------------------------------

/// "Write it up again" in cloud mode: the stored transcript goes to `POST /v1/outcomes` and the
/// outcome that comes back is stored like a job's. Runs in the background; `Ok(false)` when
/// something is already running for this meeting.
pub async fn rewrite_outcome(env: &JobEnv, pool: &SqlitePool, meeting_id: &str, summary_language: Option<String>, language: Option<String>) -> Result<bool, String> {
    let pool = pool.clone();
    let Some(guard) = FlightGuard::begin(meeting_id) else { return Ok(false) };
    let started_at = chrono::Utc::now();
    SummaryProcessesRepository::create_or_reset_process(&pool, meeting_id, started_at)
        .await
        .map_err(|e| format!("Could not start the outcome: {e}"))?;
    let (env, meeting_id) = (env.clone(), meeting_id.to_string());
    tokio::spawn(async move {
        let _guard = guard;
        match super::outcomes::write_again(&pool, &meeting_id, summary_language.as_deref(), language.as_deref()).await {
            Ok(outcome) => {
                // Announces its own failure.
                let _ = super::run::store_outcome(&env.outcome, &pool, &meeting_id, &outcome).await;
            }
            Err(e) => {
                let reason = e.to_string();
                let _ = SummaryProcessesRepository::update_process_failed(&pool, &meeting_id, started_at, &reason).await;
                env.emit_failed(&meeting_id, &reason);
            }
        }
    });
    Ok(true)
}


// --- Cancel and observe ----------------------------------------------------------------

/// Stops the cloud job of a meeting: its upload, the service's work (`DELETE /v1/jobs/{id}`), and
/// leaves the meeting with the reason "Cancelled". The audio stays on the device.
pub async fn cancel_job(env: &JobEnv, pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    if request_cancel(meeting_id) {
        // The running task finishes the job (it also polls the flag); the native upload is
        // stopped now rather than at the next status check.
        if let (Some(path), Some(uploads)) = (pending::get(pool, meeting_id).await.and_then(|j| j.audio_path), seams::background_uploads()) {
            uploads.cancel_upload(&path).await;
        }
        return Ok(());
    }
    // Nothing runs here: a job a previous launch left (or that is waiting for its result).
    if pending::get(pool, meeting_id).await.is_none() {
        return Ok(());
    }
    match super::run::processor_for_meeting(pool, meeting_id).await {
        Some(processor) => cancel_cleanup(pool, &processor, meeting_id).await,
        None => {
            pending::clear(pool, meeting_id).await;
            sync_background_poll(pool).await;
        }
    }
    fail_meeting(env, pool, meeting_id, CANCELLED_REASON).await;
    Ok(())
}

/// Where a meeting's cloud job stands, for a screen that polls instead of listening.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    /// A job runs in this process (upload, wait or store).
    pub running: bool,
    /// The service holds a job for this meeting that is not settled yet.
    pub sent: bool,
    /// Seconds transcribed so far, when the service said.
    pub transcribed_until: Option<f64>,
    /// "queued", "transcribing", "writing", "done", "failed", "cancelled": the service's word.
    pub status: Option<String>,
    /// Why the last attempt stopped, when it did.
    pub failure_reason: Option<String>,
}

/// One look at a meeting's cloud job (asks the service when a job id is known).
pub async fn poll_job(pool: &SqlitePool, meeting_id: &str) -> JobProgress {
    let running = is_in_flight(meeting_id);
    let row = pending::get(pool, meeting_id).await;
    let sent = row.as_ref().map_or(false, |j| j.job_id.is_some());
    let (mut transcribed_until, mut status) = (None, None);
    if let (Some(job_id), Some(processor)) = (row.and_then(|j| j.job_id), super::run::processor_for_meeting(pool, meeting_id).await) {
        if let Ok(s) = processor.status(&JobHandle { job_id }).await {
            transcribed_until = Some(s.transcribed_until);
            status = serde_json::to_value(s.status).ok().and_then(|v| v.as_str().map(str::to_string));
        }
    }
    let failure_reason = crate::partial::load_coverage(pool, meeting_id).await.ok().and_then(|c| c.failure_reason).filter(|_| !running);
    JobProgress { running, sent, transcribed_until, status, failure_reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use axum::{
        extract::{Multipart, Path as AxPath, State as AxState},
        http::StatusCode,
        routing::{get, post},
        Json, Router,
    };
    use serde_json::json;

    #[test]
    fn the_estimate_grows_with_the_audio_and_is_never_negative() {
        assert_eq!(estimate_seconds(0.0), 30.0);
        assert_eq!(estimate_seconds(-5.0), 30.0);
        assert_eq!(estimate_seconds(3600.0), 30.0 + 60.0 * 12.0);
    }

    #[test]
    fn every_failure_says_the_audio_is_kept_and_a_retry_sends_it_all_again() {
        for e in [
            CloudError::NoPlan,
            CloudError::QuotaExceeded,
            CloudError::Capacity,
            CloudError::RateLimited { retry_after_secs: 30 },
            CloudError::Service("connection refused".into()),
            CloudError::NotAvailable,
            CloudError::NotSignedIn,
        ] {
            let reason = failure_reason(&e);
            assert!(reason.contains("saved on this device"), "{reason}");
            assert!(reason.contains("whole recording again"), "{reason}");
        }
        assert!(failure_reason(&CloudError::NoPlan).contains("needs a plan"));
        assert!(failure_reason(&CloudError::RateLimited { retry_after_secs: 30 }).contains("30 seconds"));
        assert!(failure_reason(&CloudError::Service("offline".into())).contains("(offline)"));
        assert!(failure_reason(&CloudError::Cancelled).starts_with("Cancelled"));
    }

    #[test]
    fn only_a_take_with_no_lines_starts_a_job_and_a_transcript_is_written_again_from_the_text() {
        assert_eq!(route_write(true, false, true, 0, true), WriteRoute::AlreadyRunning);
        assert_eq!(route_write(true, false, false, 5, true), WriteRoute::AlreadyRunning);
        assert_eq!(route_write(false, true, true, 0, true), WriteRoute::AlreadyRunning, "a sent job is waited for, not sent again");
        assert_eq!(route_write(false, false, true, 0, true), WriteRoute::CloudJob);
        assert_eq!(route_write(false, false, true, 0, false), WriteRoute::Local, "no audio: nothing to upload");
        assert_eq!(route_write(false, false, true, 12, true), WriteRoute::CloudRewrite, "a transcript is never re-uploaded: its text is rewritten");
        assert_eq!(route_write(false, false, false, 12, true), WriteRoute::Local, "no cloud connection: the model on this device");
        assert_eq!(route_write(false, false, false, 0, true), WriteRoute::Local, "device mode never uploads");
    }

    #[tokio::test]
    async fn ask_each_time_writes_in_the_cloud_only_for_a_meeting_answered_yes() {
        use crate::cloud::processing::{set_meeting_choice, PROCESS_ON_KEY};
        use crate::settings::kv::set_setting;
        let pool = crate::test_support::test_pool().await;
        seed_meeting(&pool, "m1").await;
        seed_meeting(&pool, "m2").await;
        set_setting(&pool, PROCESS_ON_KEY, "ask").await.unwrap();
        set_setting(&pool, crate::cloud::run::URL_KEY, "https://cloud.example.com").await.unwrap();
        set_setting(&pool, crate::cloud::run::TOKEN_KEY, "t").await.unwrap();
        assert!(crate::cloud::run::processor_for_meeting(&pool, "m1").await.is_none(), "not asked: the device");
        set_meeting_choice(&pool, "m1", true).await.unwrap();
        set_meeting_choice(&pool, "m2", false).await.unwrap();
        assert!(crate::cloud::run::processor_for_meeting(&pool, "m1").await.is_some(), "yes: the cloud");
        assert!(crate::cloud::run::processor_for_meeting(&pool, "m2").await.is_none(), "keep on phone: the device");
        // A transcript is rewritten from its text in the cloud for the meeting that said yes.
        let cloud = crate::cloud::run::processor_for_meeting(&pool, "m1").await.is_some();
        assert_eq!(route_write(false, false, cloud, 12, true), WriteRoute::CloudRewrite);
        assert_eq!(route_write(false, false, false, 12, true), WriteRoute::Local);
    }

    #[test]
    fn language_auto_means_detect() {
        assert_eq!(language_for_job(None), None);
        assert_eq!(language_for_job(Some("auto".into())), None);
        assert_eq!(language_for_job(Some("auto-translate".into())), None);
        assert_eq!(language_for_job(Some("da".into())).as_deref(), Some("da"));
    }

    #[test]
    fn one_job_per_meeting_and_the_slot_is_freed_on_drop() {
        let first = FlightGuard::begin("flight-test-1").expect("first");
        assert!(is_in_flight("flight-test-1"));
        assert!(FlightGuard::begin("flight-test-1").is_none(), "a second job for the same meeting is refused");
        assert!(FlightGuard::begin("flight-test-2").is_some(), "another meeting is independent");
        drop(first);
        assert!(!is_in_flight("flight-test-1"));
        assert!(FlightGuard::begin("flight-test-1").is_some());
    }

    #[test]
    fn cancel_reaches_only_the_job_that_runs() {
        assert!(!request_cancel("cancel-test-none"), "nothing runs: nothing to stop");
        let guard = FlightGuard::begin("cancel-test-1").unwrap();
        let other = FlightGuard::begin("cancel-test-2").unwrap();
        assert!(!guard.cancel_flag().load(Ordering::SeqCst));
        assert!(request_cancel("cancel-test-1"));
        assert!(guard.cancel_flag().load(Ordering::SeqCst));
        assert!(!other.cancel_flag().load(Ordering::SeqCst), "another meeting keeps going");
        drop(guard);
        assert!(!request_cancel("cancel-test-1"), "the flag goes with the job");
        // A new job for the same meeting starts with a clean flag.
        assert!(!FlightGuard::begin("cancel-test-1").unwrap().cancel_flag().load(Ordering::SeqCst));
    }

    #[test]
    fn gone_and_unreachable_are_told_from_other_errors() {
        assert!(is_gone(&CloudError::JobGone));
        // Words in a service message that happen to read like "gone" are not a missing job.
        for m in ["HTTP 404", "Your words are gone", "Token expired", "result not found"] {
            assert!(!is_gone(&CloudError::Service(m.into())), "{m}");
        }
        assert!(!is_gone(&CloudError::Service("Failed: OpenRouter 500".into())));
        assert!(!is_gone(&CloudError::SignInRequired));
        assert!(is_unreachable(&CloudError::Service("Could not reach Skjald Cloud: timeout".into())));
        assert!(!is_unreachable(&CloudError::Service("HTTP 502".into())));
    }

    // --- the table -------------------------------------------------------------------

    async fn seed_meeting(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, transcription_error) VALUES (?, 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z', 'stopped')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_job_is_remembered_from_the_moment_the_service_answers_and_goes_with_its_meeting() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        pending::begin(&pool, "c1", "/a/audio.m4a").await.unwrap();
        let row = pending::get(&pool, "c1").await.unwrap();
        assert_eq!((row.job_id.as_deref(), row.audio_path.as_deref()), (None, Some("/a/audio.m4a")));
        assert!(!pending::has_sent_job(&pool, "c1").await);
        assert!(pending::job_ids(&pool).await.is_empty());
        pending::set_job_id(&pool, "c1", "job-9").await.unwrap();
        assert!(pending::has_sent_job(&pool, "c1").await);
        assert_eq!(pending::job_ids(&pool).await, vec!["job-9".to_string()]);
        assert_eq!(pending::list(&pool).await.len(), 1);
        // Deleting the meeting takes its row along.
        sqlx::query("DELETE FROM meetings WHERE id = 'c1'").execute(&pool).await.unwrap();
        assert!(pending::get(&pool, "c1").await.is_none());
        seed_meeting(&pool, "c2").await;
        pending::begin(&pool, "c2", "x").await.unwrap();
        pending::clear(&pool, "c2").await;
        assert!(pending::list(&pool).await.is_empty());
    }

    // --- a mock service ----------------------------------------------------------------

    #[derive(Default)]
    struct Mock {
        metadata: Option<Value>,
        /// status of GET /v1/jobs/:id
        status: String,
        status_code: u16,
        result: Option<Value>,
        result_code: u16,
        deleted: Vec<String>,
    }
    type Shared = Arc<Mutex<Mock>>;

    async fn serve(status: &str, result: Value) -> (String, Shared) {
        let shared: Shared = Arc::new(Mutex::new(Mock { status: status.into(), status_code: 200, result: Some(result), result_code: 200, ..Default::default() }));
        let app = Router::new()
            .route(
                "/v1/jobs",
                post(|AxState(s): AxState<Shared>, mut m: Multipart| async move {
                    while let Some(f) = m.next_field().await.unwrap() {
                        let name = f.name().unwrap().to_string();
                        let data = f.bytes().await.unwrap();
                        if name == "metadata" {
                            s.lock().unwrap().metadata = Some(serde_json::from_slice(&data).unwrap());
                        }
                    }
                    (StatusCode::ACCEPTED, Json(json!({"jobId": "job-1"})))
                }),
            )
            .route(
                "/v1/jobs/:id",
                get(|AxState(s): AxState<Shared>, AxPath(id): AxPath<String>| async move {
                    let g = s.lock().unwrap();
                    if id.starts_with("00000000") {
                        return (StatusCode::NOT_FOUND, Json(json!({"error": "No such job"})));
                    }
                    (StatusCode::from_u16(g.status_code).unwrap(), Json(json!({"status": g.status, "transcribedUntil": 12.0, "error": "No such job"})))
                })
                .delete(|AxState(s): AxState<Shared>, AxPath(id): AxPath<String>| async move {
                    s.lock().unwrap().deleted.push(id);
                    StatusCode::NO_CONTENT
                }),
            )
            .route(
                "/v1/jobs/:id/result",
                get(|AxState(s): AxState<Shared>| async move {
                    let g = s.lock().unwrap();
                    (StatusCode::from_u16(g.result_code).unwrap(), Json(g.result.clone().unwrap_or(json!({"error": "Failed: OpenRouter 500"}))))
                }),
            )
            .with_state(shared.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), shared)
    }

    fn cloud_result() -> Value {
        json!({
            "transcript": [
                {"start": 0.0, "end": 4.0, "speaker": "S1", "text": "Hello there"},
                {"start": 5.0, "end": 9.0, "speaker": "S2", "text": "Vi ses"}
            ],
            "speakers": [
                {"id": "S1", "seconds": 4.0, "embedding": [1.0, 0.0, 0.0], "embeddingModel": "nemo_en_titanet_small"},
                {"id": "S2", "seconds": 4.0, "embedding": [0.0, 1.0, 0.0], "embeddingModel": "nemo_en_titanet_small"}
            ],
            "outcome": {"summary": "S", "decisions": [], "actions": []}
        })
    }

    fn audio_file() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audio.m4a");
        std::fs::write(&path, vec![7u8; 4096]).unwrap();
        (dir, path)
    }

    fn input(path: &Path) -> JobInput<'_> {
        JobInput {
            audio_path: path,
            language: Some("da"),
            watch: false,
            summary_language: Some("en".into()),
            vocabulary: vec!["Skjald".into()],
            markers_ms: vec![1500],
            speaker_count: Some(6),
        }
    }

    #[test]
    fn the_request_carries_the_persons_speaker_count_and_leaves_auto_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.m4a");
        let carried = build_job_request(&input(&path));
        assert_eq!(carried.speaker_count, Some(6));
        let mut auto = input(&path);
        auto.speaker_count = None;
        assert_eq!(build_job_request(&auto).speaker_count, None);
        let wire = serde_json::to_value(build_job_request(&auto)).unwrap();
        assert!(wire.get("speakerCount").is_none(), "auto is left off the wire");
    }

    #[tokio::test]
    async fn a_linked_event_caps_the_job_when_the_person_chose_nothing() {
        use crate::database::repositories::recording_extras::CalendarEventLink;
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(speaker_count_for_job(&pool, "m1").await, None, "no event: as before");
        let link = CalendarEventLink::parse("evt-1", "google").unwrap();
        link.clone().store(&pool, "m1").await.unwrap();
        assert_eq!(speaker_count_for_job(&pool, "m1").await, None, "an event with no list says nothing");
        link.with_attendees(&["Mette", "Jonas"]).store(&pool, "m1").await.unwrap();
        assert_eq!(speaker_count_for_job(&pool, "m1").await, Some(3), "two invitees and the person");
        sqlx::query("UPDATE meetings SET expected_speaker_count = 5 WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert_eq!(speaker_count_for_job(&pool, "m1").await, Some(5), "the person's number wins");
    }

    #[test]
    fn the_request_carries_the_summary_language() {
        let p = Path::new("x.m4a");
        let r = build_job_request(&input(p));
        assert_eq!(r.summary_language.as_deref(), Some("en"));
        assert_eq!(serde_json::to_value(&r).unwrap()["summaryLanguage"], "en");
        let mut none = input(p);
        none.summary_language = Some("  ".into());
        assert!(serde_json::to_value(build_job_request(&none)).unwrap().get("summaryLanguage").is_none(), "absent lets the model follow the transcript");
    }

    #[tokio::test]
    async fn a_job_sends_both_languages_remembers_its_id_and_keeps_the_service_copy_until_released() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        pending::begin(&pool, "c1", "x").await.unwrap();
        let (base, mock) = serve("done", cloud_result()).await;
        let processor = HttpCloudProcessor::new(base, "tok");
        let (_dir, path) = audio_file();
        let out = run_job(&processor, &input(&path), Some((&pool, "c1")), flag_cancelled(&Arc::new(AtomicBool::new(false))), Duration::from_millis(5), |_, _| {})
            .await
            .unwrap();
        {
            let g = mock.lock().unwrap();
            let meta = g.metadata.clone().unwrap();
            assert_eq!(meta["summaryLanguage"], "en");
            assert_eq!(meta["language"], "da");
            assert!(g.deleted.is_empty(), "the service keeps the job until the result is stored");
        }
        assert_eq!(pending::get(&pool, "c1").await.unwrap().job_id.as_deref(), Some("job-1"), "the id was kept as soon as the service gave it");
        assert_eq!(out.lines.len(), 2);
        assert_eq!(out.speakers.len(), 2);
        assert_eq!(out.speaker_lines[1].speaker.as_deref(), Some("S2"));
        release(&pool, &processor, "c1").await;
        assert_eq!(mock.lock().unwrap().deleted, vec!["job-1".to_string()]);
        assert!(pending::get(&pool, "c1").await.is_none());
    }

    #[tokio::test]
    async fn cancelling_stops_the_wait_and_deletes_the_job_on_the_service() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        pending::begin(&pool, "c1", "x").await.unwrap();
        let (base, mock) = serve("transcribing", cloud_result()).await;
        let processor = HttpCloudProcessor::new(base, "tok");
        let (_dir, path) = audio_file();
        let flag = Arc::new(AtomicBool::new(false));
        let setter = flag.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            setter.store(true, Ordering::SeqCst);
        });
        let err = run_job(&processor, &input(&path), Some((&pool, "c1")), flag_cancelled(&flag), Duration::from_millis(20), |_, _| {}).await.unwrap_err();
        assert_eq!(err, CloudError::Cancelled);
        assert_eq!(mock.lock().unwrap().deleted, vec!["job-1".to_string()], "DELETE /v1/jobs/{{id}} was sent");
        // And the cleanup forgets the row (the audio file is not touched).
        cancel_cleanup(&pool, &processor, "c1").await;
        assert!(pending::get(&pool, "c1").await.is_none());
        assert!(path.exists());
    }

    // --- settling ---------------------------------------------------------------------

    async fn resolve(status: &str, status_code: u16, result_code: u16, result: Option<Value>) -> Result<Resolution, CloudError> {
        let (base, mock) = serve(status, json!({})).await;
        {
            let mut g = mock.lock().unwrap();
            g.status_code = status_code;
            g.result_code = result_code;
            g.result = result;
        }
        resolve_job(&HttpCloudProcessor::new(base, "tok"), &JobHandle { job_id: "job-1".into() }).await
    }

    #[tokio::test]
    async fn each_state_of_a_pending_job_is_settled_the_right_way() {
        assert!(matches!(resolve("transcribing", 200, 200, None).await, Ok(Resolution::Running(s)) if s.transcribed_until == 12.0));
        assert!(matches!(resolve("queued", 200, 200, None).await, Ok(Resolution::Running(_))));
        match resolve("done", 200, 200, Some(cloud_result())).await {
            Ok(Resolution::Done(r)) => {
                assert_eq!(r.transcript.len(), 2);
                assert_eq!(r.speakers[0].id, "S1");
            }
            other => panic!("{other:?}"),
        }
        match resolve("failed", 200, 409, None).await {
            Ok(Resolution::Failed(reason)) => {
                assert!(reason.contains("OpenRouter 500"), "{reason}");
                assert!(reason.contains("saved on this device"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        match resolve("cancelled", 200, 200, None).await {
            Ok(Resolution::Failed(reason)) => assert!(reason.starts_with("Cancelled"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(resolve("done", 404, 200, None).await, Ok(Resolution::Gone)), "404 is gone");
        assert!(matches!(resolve("done", 410, 200, None).await, Ok(Resolution::Gone)), "410 after the retention is gone");
        assert!(matches!(resolve("done", 200, 410, Some(json!({"error": "Gone"}))).await, Ok(Resolution::Gone)), "a result that expired in between is gone");
    }

    #[tokio::test]
    async fn a_service_that_cannot_be_reached_leaves_the_job_alone() {
        let r = resolve_job(&HttpCloudProcessor::new("http://127.0.0.1:9", "tok"), &JobHandle { job_id: "j".into() }).await;
        assert!(matches!(&r, Err(e) if is_unreachable(e)), "{r:?}");
    }

    // --- storing ----------------------------------------------------------------------

    #[tokio::test]
    async fn the_cloud_result_is_stored_with_its_speakers_once() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        let result: JobResult = serde_json::from_value(cloud_result()).unwrap();
        let out = JobOutput::from_result(result, 60.0);
        let dir = tempfile::tempdir().unwrap();
        let first = store_lines_and_speakers(&pool, true, "c1", dir.path(), 0.0, &out).await.unwrap();
        assert_eq!(first, 2);
        let rows: Vec<(String, Option<String>)> = sqlx::query_as("SELECT transcript, speaker_id FROM transcripts WHERE meeting_id = 'c1' ORDER BY audio_start_time").fetch_all(&pool).await.unwrap();
        assert!(rows.iter().all(|(_, s)| s.is_some()), "{rows:?}");
        assert_ne!(rows[0].1, rows[1].1, "two voices");
        let (status, err): (String, Option<String>) = sqlx::query_as("SELECT diarization_status, transcription_error FROM meetings WHERE id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!((status.as_str(), err), ("completed", None));
        // The job runs again (a retry after a restart): the coverage reaches the end of the audio.
        let c = partial::load_coverage(&pool, "c1").await.unwrap();
        let again = store_lines_and_speakers(&pool, true, "c1", dir.path(), c.transcribed_until.unwrap_or(60.0), &out).await.unwrap();
        assert_eq!(again, 0);
        let (lines,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'c1'").fetch_one(&pool).await.unwrap();
        let (speakers,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != 'speaker-me'").fetch_one(&pool).await.unwrap();
        assert_eq!((lines, speakers), (2, 2), "no duplicate lines or speakers");
    }

    #[tokio::test]
    async fn a_result_without_speakers_leaves_the_meeting_without_speakers() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        let result: JobResult = serde_json::from_value(json!({
            "transcript": [{"start": 0.0, "end": 4.0, "speaker": null, "text": "Hello"}],
            "speakers": null,
            "outcome": {"summary": "S"}
        }))
        .unwrap();
        assert!(result.speakers.is_empty(), "null speakers read as none");
        let dir = tempfile::tempdir().unwrap();
        store_lines_and_speakers(&pool, true, "c1", dir.path(), 0.0, &JobOutput::from_result(result, 10.0)).await.unwrap();
        let (sp,): (Option<String>,) = sqlx::query_as("SELECT speaker_id FROM transcripts WHERE meeting_id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!(sp, None);
    }

    #[tokio::test]
    async fn storing_the_cloud_lines_is_idempotent_and_clears_the_failure() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        let lines = vec![("Hello".to_string(), 0.0, 4_000.0), ("Vi ses".to_string(), 5_000.0, 9_000.0)];
        let first = append_lines(&pool, "c1", 0.0, 60.0, lines.clone()).await.unwrap();
        assert_eq!(first, 2);
        let c = partial::load_coverage(&pool, "c1").await.unwrap();
        assert_eq!(c.transcribed_until, Some(60.0), "covered to the end of the audio");
        let again = append_lines(&pool, "c1", c.transcribed_until.unwrap(), 60.0, lines).await.unwrap();
        assert_eq!(again, 0);
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!(count, 2);
        let (err, covered): (Option<String>, Option<f64>) =
            sqlx::query_as("SELECT transcription_error, transcription_covered_until FROM meetings WHERE id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!((err, covered), (None, Some(60.0)));
    }

    #[tokio::test]
    async fn a_failed_job_leaves_a_reason_the_processing_screen_reads_and_fails_the_pending_outcome() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        let started = chrono::Utc::now();
        SummaryProcessesRepository::create_or_reset_process(&pool, "c1", started).await.unwrap();
        let reason = failure_reason(&CloudError::Capacity);
        mark_failed(&pool, "c1", &reason).await;
        let c = partial::build_coverage(Some("/x".into()), Some(1800.0), None, None, Some(&reason));
        assert!(c.partial);
        assert_eq!(c.failure_reason.as_deref(), Some(reason.as_str()));
        let p = SummaryProcessesRepository::get_summary_data(&pool, "c1").await.unwrap().unwrap();
        assert!(p.status.eq_ignore_ascii_case("failed"));
        let (stored,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!(stored.as_deref(), Some(reason.as_str()));
    }

    #[tokio::test]
    async fn a_cancelled_meeting_keeps_the_reason_cancelled() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        mark_failed(&pool, "c1", CANCELLED_REASON).await;
        let (stored,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = 'c1'").fetch_one(&pool).await.unwrap();
        assert!(stored.unwrap().starts_with("Cancelled"));
    }

    #[tokio::test]
    async fn a_failure_keeps_the_job_only_when_the_service_was_just_unreachable() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        pending::begin(&pool, "c1", "x").await.unwrap();
        pending::set_job_id(&pool, "c1", "job-1").await.unwrap();
        settle_failure(&pool, "c1", &CloudError::Service("Could not reach Skjald Cloud: timed out".into())).await;
        assert!(pending::has_sent_job(&pool, "c1").await, "it may still finish: a later look settles it");
        settle_failure(&pool, "c1", &CloudError::Service("Failed: OpenRouter 500".into())).await;
        assert!(pending::get(&pool, "c1").await.is_none(), "a job the service failed is forgotten");
    }

    #[tokio::test]
    async fn nothing_starts_after_save_without_cloud() {
        let pool = test_pool().await;
        seed_meeting(&pool, "c1").await;
        assert!(!should_start_after_save(&pool, "c1").await, "device mode stays on the device");
    }
}
