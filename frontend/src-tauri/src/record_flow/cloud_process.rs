//! A recording made in cloud mode is recorded only (nothing is transcribed while it runs). After
//! Stop its audio goes to Skjald Cloud, and what comes back is stored exactly as the device's
//! own transcriber and outcome writer would have stored it, with the same events.
//!
//! * [`start_job`] runs the whole thing in the background for a saved meeting. It is started by
//!   `api_save_transcript` (a cloud take has no lines yet), by `api_transcribe_rest` and by
//!   `api_write_outcome` (the "Write it again" of a take that never got its transcript).
//! * It is idempotent: lines are appended through `transcribe_rest::append_scored_lines`, which
//!   drops whatever the stored transcript already covers, so a repeat never duplicates a row and
//!   never touches a line (or a correction) that exists.
//! * A failure keeps the audio, stores a reason the Processing screen shows
//!   (`meetings.transcription_error`) and leaves the meeting partial, so "Transcribe the rest"
//!   runs the job again. **A cloud retry uploads the whole recording again: there is no partial
//!   resume in this version**, and the reason says so.

use super::events;
use super::partial;
use super::transcribe_rest::{append_scored_lines, rewrite_transcripts_json};
use crate::audio::retranscription::{emit_progress, find_audio_file};
use crate::audio::transcription::confidence::ScoreMap;
use crate::cloud_processing::CloudError;
use crate::database::repositories::dictionary::DictionaryRepository;
use crate::database::repositories::recording_extras::RecordingExtrasRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::state::AppState;
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::collections::HashSet;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// How many dictionary terms are sent with the audio.
const VOCABULARY_LIMIT: i64 = 100;

/// Meetings whose cloud job is running in this process.
static IN_FLIGHT: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));

pub fn is_in_flight(meeting_id: &str) -> bool {
    IN_FLIGHT.lock().map(|s| s.contains(meeting_id)).unwrap_or(false)
}

/// Removes the meeting from the in-flight set when dropped, on every exit path.
pub struct FlightGuard(String);

impl FlightGuard {
    /// `None` when a job for this meeting is already running.
    pub fn begin(meeting_id: &str) -> Option<FlightGuard> {
        let mut set = IN_FLIGHT.lock().ok()?;
        set.insert(meeting_id.to_string()).then(|| FlightGuard(meeting_id.to_string()))
    }
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = IN_FLIGHT.lock() {
            set.remove(&self.0);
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

/// The sentence the Processing screen shows when the cloud job failed.
pub fn failure_reason(error: &CloudError) -> String {
    match error {
        CloudError::Service(detail) => {
            format!("Skjald Cloud could not process the recording ({}). {}", detail.trim(), RETRY_NOTE)
        }
        CloudError::NotAvailable | CloudError::NotSignedIn => {
            format!("Skjald Cloud is not connected. {}", RETRY_NOTE)
        }
        other => format!("{} {}", other, RETRY_NOTE),
    }
}

/// What `api_write_outcome` does for a meeting in cloud mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteRoute {
    /// The cloud job is running and will write the outcome with the transcript.
    AlreadyRunning,
    /// There is audio and no transcript at all (a take that was only recorded): run the cloud job.
    CloudJob,
    /// Use the model on this device on the stored transcript.
    Local,
}

/// Decides how an outcome request is served. `cloud` means Cloud is chosen and connected.
/// Only a meeting with no lines at all starts a job: a meeting that has a transcript (even a
/// scrubbed one, after an erasure) must never upload its audio again by way of this route.
pub fn route_write(in_flight: bool, cloud: bool, line_count: i64, has_audio: bool) -> WriteRoute {
    if in_flight {
        WriteRoute::AlreadyRunning
    } else if cloud && line_count == 0 && has_audio {
        WriteRoute::CloudJob
    } else {
        WriteRoute::Local
    }
}

/// The error for "Write it up again" in cloud mode when this device has no model: the service
/// has no endpoint that writes an outcome from text yet.
pub const NEEDS_LOCAL_MODEL: &str = "Writing again needs a model on this device in this version.";

/// The language for the job: a concrete code, or `None` for detection.
fn language_for_job(preference: Option<String>) -> Option<String> {
    preference.filter(|l| !l.is_empty() && l != "auto" && l != "auto-translate")
}

// --- The job --------------------------------------------------------------------------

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
    if is_in_flight(meeting_id) || crate::cloud_run::processor_if_cloud(pool).await.is_none() {
        return false;
    }
    partial::load_coverage(pool, meeting_id).await.map_or(false, |c| c.partial && c.folder.is_some())
}

/// Starts the cloud job for a saved meeting in the background. `Ok(false)` when one is already
/// running. By the time this returns the meeting reads as "being processed" (a pending outcome
/// row, `is_in_flight`), so the Processing screen shows its reels instead of a failure.
pub async fn start_job<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    summary_language: Option<String>,
    // The language the person picked for this run; None follows the preference.
    language: Option<String>,
) -> Result<bool, String> {
    let state = app.try_state::<AppState>().ok_or_else(|| "App state not available".to_string())?;
    let pool = state.db_manager.pool().clone();
    let processor = crate::cloud_run::processor_if_cloud(&pool)
        .await
        .ok_or_else(|| "Skjald Cloud is not connected.".to_string())?;
    let coverage = partial::load_coverage(&pool, meeting_id).await?;
    let folder = coverage.folder.clone().ok_or_else(|| "This session has no saved audio.".to_string())?;
    let audio_path = find_audio_file(&folder).map_err(|_| "This session has no saved audio.".to_string())?;
    let Some(guard) = FlightGuard::begin(meeting_id) else { return Ok(false) };

    let started_at = chrono::Utc::now();
    SummaryProcessesRepository::create_or_reset_process(&pool, meeting_id, started_at)
        .await
        .map_err(|e| format!("Could not start the outcome: {e}"))?;
    let _ = super::failure::store_reason(&pool, meeting_id, None).await;

    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let _guard = guard;
        let outcome = run(&app, &pool, &processor, &meeting_id, &folder, &audio_path, coverage.transcribed_until, summary_language, language).await;
        if let Err((reason, transcript_saved)) = outcome {
            log::warn!("Cloud processing of {} failed: {}", meeting_id, reason);
            let _ = SummaryProcessesRepository::update_process_failed(&pool, &meeting_id, started_at, &reason).await;
            events::emit_outcome_failed(&app, &meeting_id, &reason);
            if !transcript_saved {
                let _ = app.emit(events::RETRANSCRIPTION_ERROR, events::retranscription_error_payload(&meeting_id, &reason));
            }
        }
    });
    Ok(true)
}

/// Upload, wait, store the transcript, store the outcome. `Err` carries the reason to show and
/// whether the transcript was saved before it failed; for an upload or service failure the reason
/// has already been stored on the meeting.
#[allow(clippy::too_many_arguments)]
async fn run<R: Runtime>(
    app: &AppHandle<R>,
    pool: &SqlitePool,
    processor: &crate::cloud_client::HttpCloudProcessor,
    meeting_id: &str,
    folder: &std::path::Path,
    audio_path: &std::path::Path,
    transcribed_until: Option<f64>,
    summary_language: Option<String>,
    language: Option<String>,
) -> Result<(), (String, bool)> {
    emit_progress(app, meeting_id, "transcribing", 10, "Sending the audio to Skjald Cloud...");
    let vocabulary = DictionaryRepository::top_terms(pool, VOCABULARY_LIMIT).await.unwrap_or_default();
    let markers_ms: Vec<u64> = RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map(|e| e.markers.iter().map(|m| (m.t.max(0.0) * 1000.0) as u64).collect())
        .unwrap_or_default();
    let language = language_for_job(language.or_else(crate::get_language_preference_internal));
    let watch = is_watch(pool, meeting_id).await;

    let progress_app = app.clone();
    let progress_id = meeting_id.to_string();
    let out = crate::cloud_run::transcribe_in_cloud_with(
        processor,
        audio_path,
        language.as_deref(),
        watch,
        summary_language,
        vocabulary,
        markers_ms,
        move |done, total| {
            let pct = if total > 0.0 { 10 + ((done / total).min(1.0) * 70.0) as u32 } else { 10 };
            emit_progress(&progress_app, &progress_id, "transcribing", pct, "Skjald Cloud is writing it up...");
        },
        || false,
    )
    .await
    .map_err(|e| failure_reason(&e));
    let out = match out {
        Ok(out) => out,
        Err(reason) => {
            let _ = super::failure::store_reason(pool, meeting_id, Some(&reason)).await;
            return Err((reason, false));
        }
    };

    emit_progress(app, meeting_id, "saving", 80, "Saving transcripts...");
    let appended = append_scored_lines(
        pool,
        meeting_id,
        transcribed_until.unwrap_or(0.0),
        out.duration_seconds,
        out.lines,
        &ScoreMap::new(),
    )
    .await
    .map_err(|e| (e.to_string(), false))?;
    rewrite_transcripts_json(pool, meeting_id, folder).await;
    crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    emit_progress(app, meeting_id, "complete", 100, "Transcription complete");
    let _ = app.emit(
        events::RETRANSCRIPTION_COMPLETE,
        events::retranscription_complete_payload(meeting_id, appended.lines, out.duration_seconds, language.as_deref(), "rest"),
    );
    // Stores the outcome and announces it (`outcome-written`); a failure announces itself.
    crate::cloud_run::store_outcome(app, pool, meeting_id, &out.outcome).await.map_err(|e| (e, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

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
    }

    #[test]
    fn only_a_take_with_no_lines_starts_a_job_from_write_outcome() {
        assert_eq!(route_write(true, true, 0, true), WriteRoute::AlreadyRunning);
        assert_eq!(route_write(true, false, 5, true), WriteRoute::AlreadyRunning);
        assert_eq!(route_write(false, true, 0, true), WriteRoute::CloudJob);
        assert_eq!(route_write(false, true, 0, false), WriteRoute::Local, "no audio: nothing to upload");
        assert_eq!(route_write(false, true, 12, true), WriteRoute::Local, "a transcript is never re-uploaded by writing again");
        assert_eq!(route_write(false, false, 0, true), WriteRoute::Local, "device mode never uploads");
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

    async fn seed_empty_take(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, transcription_error) VALUES ('c1', 'T', '2026-09-30T10:00:00Z', '2026-09-30T10:00:00Z', 'stopped')")
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn storing_the_cloud_lines_is_idempotent_and_clears_the_failure() {
        let pool = test_pool().await;
        seed_empty_take(&pool).await;
        let lines = vec![("Hello".to_string(), 0.0, 4_000.0), ("Vi ses".to_string(), 5_000.0, 9_000.0)];
        let first = append_scored_lines(&pool, "c1", 0.0, 60.0, lines.clone(), &ScoreMap::new()).await.unwrap();
        assert_eq!(first.lines, 2);
        // The retry after a restart: the coverage now reaches 9 s and the audio is 60 s.
        let c = partial::load_coverage(&pool, "c1").await.unwrap();
        assert_eq!(c.transcribed_until, Some(60.0), "covered to the end of the audio");
        let again = append_scored_lines(&pool, "c1", c.transcribed_until.unwrap(), 60.0, lines, &ScoreMap::new()).await.unwrap();
        assert_eq!(again.lines, 0);
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = 'c1'").fetch_one(&pool).await.unwrap();
        assert_eq!(count, 2);
        let (err, covered): (Option<String>, Option<f64>) =
            sqlx::query_as("SELECT transcription_error, transcription_covered_until FROM meetings WHERE id = 'c1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!((err, covered), (None, Some(60.0)));
    }

    #[tokio::test]
    async fn a_failed_job_leaves_a_reason_the_processing_screen_reads() {
        let pool = test_pool().await;
        seed_empty_take(&pool).await;
        let reason = failure_reason(&CloudError::Capacity);
        super::super::failure::store_reason(&pool, "c1", Some(&reason)).await.unwrap();
        let c = partial::build_coverage(Some("/x".into()), Some(1800.0), None, None, Some(&reason));
        assert!(c.partial);
        assert_eq!(c.failure_reason.as_deref(), Some(reason.as_str()));
    }

    #[tokio::test]
    async fn nothing_starts_after_save_without_cloud() {
        let pool = test_pool().await;
        seed_empty_take(&pool).await;
        assert!(!should_start_after_save(&pool, "c1").await, "device mode stays on the device");
    }
}
