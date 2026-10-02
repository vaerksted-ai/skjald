//! Tauri commands for Skjald v2 sessions: tags, transcript corrections, and
//! sending an outcome to a destination.

use crate::database::models::{Tag, TranscriptEdit, WebhookDelivery};
use crate::database::repositories::recording_extras::{RecordingExtras, RecordingExtrasRepository};
use crate::database::repositories::tag::{TagError, TagsRepository};
use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::state::AppState;
use crate::webhooks::outcome::{self, DeviceInfo};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime, State};

fn tag_err(e: TagError) -> String {
    e.to_string()
}

#[tauri::command]
pub async fn api_list_tags(state: State<'_, AppState>) -> Result<Vec<Tag>, String> {
    TagsRepository::list(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to list tags: {}", e))
}

/// Creates a tag, or returns the existing one with the same name in any casing.
#[tauri::command]
pub async fn api_create_tag(state: State<'_, AppState>, name: String) -> Result<Tag, String> {
    TagsRepository::ensure(state.db_manager.pool(), &name).await.map_err(tag_err)
}

/// Renames a tag on every meeting and rule.
#[tauri::command]
pub async fn api_rename_tag(state: State<'_, AppState>, from: String, to: String) -> Result<Tag, String> {
    TagsRepository::rename(state.db_manager.pool(), &from, &to).await.map_err(tag_err)
}

/// Deletes a tag: its meetings become untagged and its rule is removed.
#[tauri::command]
pub async fn api_delete_tag(state: State<'_, AppState>, name: String) -> Result<bool, String> {
    TagsRepository::delete(state.db_manager.pool(), &name)
        .await
        .map_err(|e| format!("Failed to delete tag: {}", e))
}

/// Tags (or with `tag: null`, untags) a meeting. Never sends anything.
#[tauri::command]
pub async fn api_set_meeting_tag(
    state: State<'_, AppState>,
    meeting_id: String,
    tag: Option<String>,
) -> Result<Option<Tag>, String> {
    TagsRepository::set_meeting_tag(state.db_manager.pool(), &meeting_id, tag.as_deref())
        .await
        .map_err(tag_err)
}

#[tauri::command]
pub async fn api_get_transcript_edits(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Vec<TranscriptEdit>, String> {
    TranscriptEditsRepository::list_for_meeting(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript corrections: {}", e))
}

/// Corrects one line as an overlay (the original is kept). `speaker_id`
/// overrides the speaker for this line only; "Every line from this voice"
/// is `api_rename_speaker` instead, which renames the voice everywhere.
/// Returns the stored correction, or null when the line is back to original.
///
/// `add_to_vocabulary` decides whether the corrected word goes into the vocabulary:
/// `true` adds it even if "learn corrected words" is off, `false` never does, and
/// omitting it lets that preference decide (then only a proper-noun-like word is learned,
/// as with dictation). Learning is best-effort and never fails the correction.
#[tauri::command]
pub async fn api_edit_transcript_line<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    line_id: String,
    text: Option<String>,
    speaker_id: Option<String>,
    add_to_vocabulary: Option<bool>,
) -> Result<Option<TranscriptEdit>, String> {
    let pool = state.db_manager.pool();
    let edit = TranscriptEditsRepository::set(pool, &meeting_id, &line_id, text.as_deref(), speaker_id.as_deref())
        .await
        .map_err(|e| format!("Failed to save the correction: {}", e))?;

    if let Some(corrected) = edit.as_ref().and_then(|e| e.text.as_deref()) {
        let learn = add_to_vocabulary.unwrap_or_else(|| crate::app_preferences::load_app_preferences(&app).auto_add_to_dictionary);
        if learn {
            learn_from_line_edit(pool, &meeting_id, &line_id, corrected, add_to_vocabulary == Some(true)).await;
        }
    }

    crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;
    Ok(edit)
}

/// Puts what a correction changed into the vocabulary. `explicit`: the user asked for it
/// (any changed word), otherwise only proper-noun-like words. Best-effort.
async fn learn_from_line_edit(pool: &SqlitePool, meeting_id: &str, line_id: &str, corrected: &str, explicit: bool) {
    let original: Result<Option<(String,)>, _> =
        sqlx::query_as("SELECT transcript FROM transcripts WHERE id = ? AND meeting_id = ?")
            .bind(line_id)
            .bind(meeting_id)
            .fetch_optional(pool)
            .await;
    let Ok(Some((original,))) = original else { return };
    for c in crate::dictionary::correction::line_edit_corrections(&original, corrected, !explicit) {
        crate::dictionary::contribute_correction(pool, &c.misheard, &c.corrected, "correction").await;
    }
}

/// Sends a meeting's outcome to one destination now ("Send to <destination>").
/// Returns the delivery after its first attempt (or once the wait runs out),
/// so the Send sheet can show done / failed with the status code and attempt.
#[tauri::command]
pub async fn api_send_outcome<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    webhook_id: String,
) -> Result<WebhookDelivery, String> {
    let pool = state.db_manager.pool();
    let webhook = WebhooksRepository::get(pool, &webhook_id)
        .await
        .map_err(|e| format!("Failed to load destination: {}", e))?
        .ok_or_else(|| "Destination not found".to_string())?;
    let device = DeviceInfo::current(app.package_info().version.to_string());
    let delivery = outcome::send_outcome(pool, &meeting_id, webhook, &device).await?;
    Ok(
        outcome::wait_for_first_attempt(pool, &delivery.id, std::time::Duration::from_secs(15))
            .await
            .unwrap_or(delivery),
    )
}

/// Every outcome delivery for a meeting, newest first -- the session's `sent` list.
#[tauri::command]
pub async fn api_list_meeting_sends(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Vec<WebhookDelivery>, String> {
    WebhookDeliveriesRepository::list_for_meeting(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|e| format!("Failed to load sends: {}", e))
}

/// Stores what the recording screen collected (consent record, markers, gaps,
/// typed notes) once the recording has been saved as `meeting_id`.
#[tauri::command]
pub async fn api_save_recording_extras(
    state: State<'_, AppState>,
    meeting_id: String,
    extras: RecordingExtras,
) -> Result<(), String> {
    // Markers and notes journaled while recording join what the webview sent.
    let extras = crate::audio::recording_extras::take_merged(extras);
    RecordingExtrasRepository::save(state.db_manager.pool(), &meeting_id, &extras)
        .await
        .map_err(|e| format!("Failed to save the recording's notes and markers: {}", e))
}

/// Remembers which calendar event the take that just started is for (a reminder's Record, the
/// Home "Today" row), so the session is linked to it when saved. A bad id or source clears it.
#[tauri::command]
pub fn recording_set_calendar_event(id: Option<String>, source: Option<String>, attendees: Option<Vec<String>>) {
    let link = match (id, source) {
        (Some(id), Some(source)) => crate::database::repositories::recording_extras::CalendarEventLink::parse(&id, &source)
            .map(|link| link.with_attendees(&attendees.unwrap_or_default())),
        _ => None,
    };
    crate::audio::recording_extras::set_calendar_event(link);
}

#[tauri::command]
pub async fn api_get_recording_extras(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<RecordingExtras, String> {
    RecordingExtrasRepository::load(state.db_manager.pool(), &meeting_id)
        .await
        .map_err(|e| format!("Failed to load the recording's notes and markers: {}", e))
}

/// The summary model's input for a meeting: `[mm:ss] Speaker: text` per line
/// (the same shape the desktop summary flow sends), corrections applied, then
/// the notes typed during the meeting so the outcome merges them.
pub async fn outcome_input_text(pool: &SqlitePool, meeting_id: &str) -> Result<String, String> {
    let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript: {}", e))?;
    let edits = TranscriptEditsRepository::list_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript corrections: {}", e))?;
    let resolved = crate::database::repositories::transcript_edit::apply_edits(&lines, &edits);
    let speaker_ids: Vec<String> = resolved.iter().filter_map(|l| l.speaker_id.clone()).collect();
    let names: std::collections::HashMap<String, String> =
        crate::database::repositories::speaker::SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids)
            .await
            .map_err(|e| format!("Failed to load speakers: {}", e))?
            .into_iter()
            .map(|sp| (sp.id, sp.display_name))
            .collect();
    let stamp = |t: f64| {
        let secs = t.max(0.0).floor() as u64;
        format!("[{:02}:{:02}]", secs / 60, secs % 60)
    };

    let mut text: Vec<String> = resolved
        .iter()
        .map(|l| {
            let when = l.t.map(stamp).unwrap_or_default();
            match l.speaker_id.as_ref().and_then(|id| names.get(id)) {
                Some(name) => format!("{} {}: {}", when, name, l.text),
                None => format!("{} {}", when, l.text),
            }
        })
        .collect();

    let extras = RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load notes: {}", e))?;
    if !extras.notes.is_empty() {
        text.push(String::new());
        text.push("Notes typed during the meeting:".to_string());
        text.extend(extras.notes.iter().map(|n| format!("{} {}", stamp(n.t), n.text)));
    }
    Ok(text.join("\n"))
}

/// Writes (or rewrites) a meeting's outcome with the configured summary model,
/// in the background: Processing calls this right after a recording is saved,
/// so the outcome no longer waits for the session page to be opened. Progress
/// is the existing summary status (`api_get_summary`); completion fires the
/// tag rule and the outcome_ready notification.
#[tauri::command]
pub async fn api_write_outcome<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
    // The meeting's summary language (its override, or the detected transcript
    // language), resolved by the frontend; None lets the model follow the transcript.
    summary_language: Option<String>,
) -> Result<crate::summary::commands::ProcessTranscriptResponse, String> {
    let pool = state.db_manager.pool().clone();
    // Skjald Cloud writes the outcome together with the transcript. The Processing screen asks
    // for one right after, which must not replace it with a local rewrite (or fail for someone
    // with no local model). Only a fresh one is left alone: "Write it up again" later still runs.
    if let Ok(Some(existing)) =
        crate::database::repositories::summary::SummaryProcessesRepository::get_summary_data(&pool, &meeting_id).await
    {
        if existing.status.eq_ignore_ascii_case("completed")
            && crate::cloud_run::cloud_outcome_is_fresh(existing.result.as_deref(), existing.updated_at, chrono::Utc::now())
        {
            return Ok(crate::summary::commands::ProcessTranscriptResponse {
                message: "The outcome was written by Skjald Cloud".to_string(),
                process_id: meeting_id,
            });
        }
    }
    // Skjald Cloud: a take that was only recorded has no transcript yet; the cloud job writes
    // both. A meeting that has a transcript is written again from its text by the service
    // (`POST /v1/outcomes`), or with the model on this device when Cloud is not connected.
    let cloud = crate::cloud_run::processor_if_cloud(&pool).await.is_some();
    let route = {
        use crate::record_flow::cloud_process as cp;
        let in_flight = cp::is_in_flight(&meeting_id);
        // A job the service already holds (a locked phone, a closed app) is settled by resume, not repeated.
        let pending = cp::jobs::has_sent_job(&pool, &meeting_id).await;
        let (lines,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
            .bind(&meeting_id)
            .fetch_one(&pool)
            .await
            .map_err(|e| format!("Failed to read the transcript: {}", e))?;
        let has_audio = cloud && !in_flight && lines == 0 && {
            crate::record_flow::partial::load_coverage(&pool, &meeting_id).await?.audio_duration.is_some()
        };
        cp::route_write(in_flight, pending, cloud, lines, has_audio)
    };
    match route {
        crate::record_flow::cloud_process::WriteRoute::AlreadyRunning => {
            return Ok(crate::summary::commands::ProcessTranscriptResponse {
                message: "Skjald Cloud is writing the outcome".to_string(),
                process_id: meeting_id,
            });
        }
        crate::record_flow::cloud_process::WriteRoute::CloudJob => {
            crate::record_flow::cloud_process::start_job(&app, &meeting_id, summary_language, None).await?;
            return Ok(crate::summary::commands::ProcessTranscriptResponse {
                message: "Skjald Cloud is transcribing and writing the outcome".to_string(),
                process_id: meeting_id,
            });
        }
        crate::record_flow::cloud_process::WriteRoute::CloudRewrite => {
            crate::record_flow::cloud_process::rewrite_outcome(&app, &meeting_id, summary_language).await?;
            return Ok(crate::summary::commands::ProcessTranscriptResponse {
                message: "Skjald Cloud is writing the outcome again".to_string(),
                process_id: meeting_id,
            });
        }
        crate::record_flow::cloud_process::WriteRoute::Local => {}
    }
    let text = outcome_input_text(&pool, &meeting_id).await?;
    if text.trim().is_empty() {
        return Err("There is no transcript to write an outcome from yet".to_string());
    }
    let config = crate::database::repositories::setting::SettingsRepository::get_model_config(&pool)
        .await
        .map_err(|e| format!("Failed to load the summary model setting: {}", e))?
        .ok_or_else(|| "No summary model is set up".to_string())?;
    // The on-device model runs on the GPU, which iOS refuses to a backgrounded app: an import or
    // a Watch session finishing while away waits here until the app is in front.
    // Not forever: the startup resume loop writes outcomes one after another, and a wait that never
    // ends would hold back every one behind it. The outcome is left for the next time the app is
    // in front.
    if cfg!(target_os = "ios") && config.provider == "builtin-ai" {
        let waited = tokio::time::timeout(
            std::time::Duration::from_secs(10 * 60),
            crate::foreground::wait_for_foreground_named(
                &std::sync::atomic::AtomicBool::new(false),
                None,
                "Writing the outcome",
            ),
        )
        .await;
        if waited.is_err() {
            return Err("The outcome is written while Skjald is open on screen. Open the app to finish it.".to_string());
        }
    }
    crate::summary::commands::api_process_transcript(
        app,
        state,
        text,
        config.provider,
        config.model,
        Some(meeting_id),
        None,
        None,
        None,
        Some(OUTCOME_TEMPLATE.to_string()),
        summary_language,
        None,
    )
    .await
}

/// The desktop's default summary template: Summary / Key Decisions / Action
/// Items, which is what the outcome parser splits.
const OUTCOME_TEMPLATE: &str = "standard_meeting";

/// What the Processing screen shows for a just-saved session.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessingInfo {
    pub title: String,
    /// Seconds recorded.
    pub duration: f64,
    pub marker_count: usize,
    /// An imported file rather than a recording (changes the estimate sentence).
    pub imported: bool,
    pub tag: Option<String>,
    /// Destination name when the tag has an automatic rule.
    pub rule_destination: Option<String>,
    /// Seconds writing the outcome should take on this device.
    pub estimate_seconds: f64,
    /// Seconds of audio covered by the stored transcript (the last line's end);
    /// null when there is no transcript.
    pub transcribed_until: Option<f64>,
    /// Seconds of the saved audio file; null when there is none or its length is unknown.
    pub audio_duration: Option<f64>,
    /// Why transcription stopped early. Only set when `partial`.
    pub failure_reason: Option<String>,
    /// The transcript ends more than 10 s before the audio does.
    pub partial: bool,
    /// Transcribing was put off (the recording ended in the background, or the take was
    /// recovered without its lines); the Processing screen transcribes the rest by itself
    /// instead of showing a failure.
    pub deferred: bool,
}

/// Outcome-writing time per recorded second when this device has no history
/// yet: about 2 minutes for a 48-minute meeting (the design's reference).
const DEFAULT_OUTCOME_SECONDS_PER_SECOND: f64 = 120.0 / (48.0 * 60.0);

/// This device's real-time factor for writing outcomes: the median ratio of
/// summary processing time to recording length over past sessions.
async fn outcome_real_time_factor(pool: &SqlitePool) -> f64 {
    let rows: Vec<(f64, Option<String>, Option<String>, Option<f64>)> = sqlx::query_as(
        "SELECT sp.processing_time, m.started_at, m.ended_at,
                (SELECT MAX(t.audio_end_time) FROM transcripts t WHERE t.meeting_id = m.id)
         FROM summary_processes sp JOIN meetings m ON m.id = sp.meeting_id
         WHERE sp.status = 'completed' AND sp.processing_time > 0
         ORDER BY sp.updated_at DESC LIMIT 20",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    let mut ratios: Vec<f64> = rows
        .into_iter()
        .filter_map(|(processing, started, ended, last_line)| {
            let length = match (started.as_deref().and_then(parse), ended.as_deref().and_then(parse)) {
                (Some(a), Some(b)) => (b - a).num_milliseconds() as f64 / 1000.0,
                _ => last_line.unwrap_or(0.0),
            };
            (length > 60.0).then(|| processing / length)
        })
        .collect();
    if ratios.is_empty() {
        return DEFAULT_OUTCOME_SECONDS_PER_SECOND;
    }
    ratios.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    ratios[ratios.len() / 2]
}

#[tauri::command]
pub async fn api_get_processing_info(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<ProcessingInfo, String> {
    let pool = state.db_manager.pool();
    let session = load_timeline(pool)
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .into_iter()
        .find(|s| s.id == meeting_id)
        .ok_or_else(|| "Session not found".to_string())?;
    let extras = RecordingExtrasRepository::load(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load markers: {}", e))?;
    let rule_destination = match session.tag.as_deref() {
        Some(tag) => WebhooksRepository::find_by_auto_tag(pool, tag)
            .await
            .map_err(|e| format!("Failed to load the tag's rule: {}", e))?
            .map(|w| w.name.unwrap_or(w.url)),
        None => None,
    };
    let duration = session.duration.unwrap_or(0.0);
    let mut coverage = crate::record_flow::partial::load_coverage(pool, &meeting_id).await?;
    // A cloud job in flight is neither a failure nor "transcribe the rest by itself": the screen
    // shows its reels until `outcome-written` / `outcome-failed`.
    let cloud_in_flight = crate::record_flow::cloud_process::is_in_flight(&meeting_id);
    if cloud_in_flight {
        coverage.partial = false;
        coverage.failure_reason = None;
    }
    let estimate_seconds = if cloud_in_flight {
        crate::record_flow::cloud_process::estimate_seconds(coverage.audio_duration.unwrap_or(duration))
    } else {
        duration * outcome_real_time_factor(pool).await
    };
    Ok(ProcessingInfo {
        title: session.title,
        duration,
        marker_count: extras.markers.len(),
        imported: matches!(session.status, Some("imported") | Some("watch")),
        tag: session.tag,
        rule_destination,
        estimate_seconds,
        transcribed_until: coverage.transcribed_until,
        audio_duration: coverage.audio_duration,
        deferred: coverage.partial
            && crate::record_flow::failure::is_resumable(coverage.failure_reason.as_deref()),
        failure_reason: coverage.failure_reason,
        partial: coverage.partial,
    })
}

/// An outcome item with the moment it refers to, when the model gave one.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OutcomeItem {
    pub t: Option<f64>,
    pub text: String,
    /// Who the task is for, when the write-up named one (actions only).
    pub owner: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutcome {
    /// Summary status: "completed", "pending", "failed", "cancelled", or "none".
    pub status: String,
    pub summary: String,
    pub decisions: Vec<OutcomeItem>,
    pub actions: Vec<OutcomeItem>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLine {
    pub id: String,
    pub t: Option<f64>,
    pub end: Option<f64>,
    pub speaker_id: Option<String>,
    pub speaker_name: Option<String>,
    pub text: String,
    pub edited: bool,
    /// 0 to 1, from the engine's own word probabilities. Null when the engine gave none
    /// (Parakeet before this existed, imported text, sessions from before it was kept).
    /// A corrected line keeps the engine's original value here.
    pub confidence: Option<f32>,
    /// True only when `confidence` is under `LOW_CONFIDENCE_BELOW` and the line has not
    /// been corrected. Never true on a null confidence.
    pub low_confidence: bool,
    /// The word the engine was least sure of, as it wrote it. Only while the line still
    /// reads as the engine wrote it.
    pub uncertain_word: Option<String>,
    /// Where `uncertain_word` stands in `text`: Unicode scalar offsets, end exclusive.
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSpeaker {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTarget {
    pub id: String,
    pub name: String,
}

/// Everything the Session screen shows (design handoff §7).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub duration: Option<f64>,
    pub languages: Vec<String>,
    pub tag: Option<String>,
    /// The destination the tag sends to on its own, if any.
    pub rule_destination: Option<String>,
    /// What "Send to <destination>" targets: the tag's rule, else the first destination.
    pub send_target: Option<SessionTarget>,
    pub outcome: SessionOutcome,
    pub extras: RecordingExtras,
    /// The calendar event this was recorded for, when it was started from one. Nothing is
    /// written back to the event yet.
    pub calendar_event: Option<crate::database::repositories::recording_extras::CalendarEventLink>,
    pub lines: Vec<SessionLine>,
    pub speakers: Vec<SessionSpeaker>,
    /// The recording on disk, allowed for playback through the asset protocol.
    pub audio_path: Option<String>,
    pub audio_bytes: Option<u64>,
    /// The session's folder (transcribe again, open in Finder).
    pub folder_path: Option<String>,
    /// Speaker separation is running for this session.
    pub diarization_running: bool,
}

#[tauri::command]
pub async fn api_get_session<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<SessionView, String> {
    let pool = state.db_manager.pool();
    let meeting = crate::database::repositories::meeting::MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .ok_or_else(|| "Session not found".to_string())?;
    let timeline = load_timeline_for(pool, Some(&meeting_id))
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .into_iter()
        .next()
        .ok_or_else(|| "Session not found".to_string())?;

    // Outcome.
    let process = crate::database::repositories::summary::SummaryProcessesRepository::get_summary_data(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load the outcome: {}", e))?;
    let status = process.as_ref().map(|p| p.status.to_lowercase()).unwrap_or_else(|| "none".into());
    let content = crate::webhooks::outcome::load_outcome(pool, &meeting_id).await?.unwrap_or_default();
    let items = |list: Vec<String>| {
        list.into_iter()
            .map(|item| {
                let (t, text) = crate::webhooks::outcome::split_timestamp(&item);
                OutcomeItem { t, text, owner: None }
            })
            .collect::<Vec<_>>()
    };
    let with_owners = |list: Vec<OutcomeItem>| {
        list.into_iter()
            .map(|item| {
                let (text, owner) = crate::webhooks::outcome::split_owner(&item.text);
                OutcomeItem { t: item.t, text, owner }
            })
            .collect::<Vec<_>>()
    };
    let outcome = SessionOutcome {
        status,
        summary: content.summary,
        decisions: items(content.decisions),
        actions: with_owners(items(content.actions)),
        error: process.and_then(|p| p.error),
    };

    // Transcript with corrections and speaker names.
    let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript: {}", e))?;
    let ends: std::collections::HashMap<String, Option<f64>> =
        lines.iter().map(|l| (l.id.clone(), l.audio_end_time)).collect();
    let originals: std::collections::HashMap<String, String> =
        lines.iter().map(|l| (l.id.clone(), l.transcript.clone())).collect();
    let confidences = crate::database::repositories::transcript_confidence::for_meeting(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript confidence: {}", e))?;
    let edits = TranscriptEditsRepository::list_for_meeting(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript corrections: {}", e))?;
    let resolved = crate::database::repositories::transcript_edit::apply_edits(&lines, &edits);
    let mut speaker_ids: Vec<String> = Vec::new();
    for id in resolved.iter().filter_map(|l| l.speaker_id.clone()) {
        if !speaker_ids.contains(&id) {
            speaker_ids.push(id);
        }
    }
    let names: std::collections::HashMap<String, String> =
        crate::database::repositories::speaker::SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids)
            .await
            .map_err(|e| format!("Failed to load speakers: {}", e))?
            .into_iter()
            .map(|sp| (sp.id, sp.display_name))
            .collect();
    let speakers = speaker_ids
        .iter()
        .filter_map(|id| names.get(id).map(|name| SessionSpeaker { id: id.clone(), name: name.clone() }))
        .collect();
    let lines = resolved
        .into_iter()
        .map(|l| {
            let view = crate::database::repositories::transcript_confidence::line_view(
                confidences.get(&l.id),
                originals.get(&l.id).map(String::as_str).unwrap_or(""),
                &l.text,
                l.edited,
            );
            SessionLine {
                end: ends.get(&l.id).copied().flatten(),
                speaker_name: l.speaker_id.as_ref().and_then(|id| names.get(id).cloned()),
                id: l.id,
                t: l.t,
                speaker_id: l.speaker_id,
                text: l.text,
                edited: l.edited,
                confidence: view.confidence,
                low_confidence: view.low_confidence,
                uncertain_word: view.uncertain_word,
                uncertain_start: view.uncertain_start,
                uncertain_end: view.uncertain_end,
            }
        })
        .collect();

    // Destinations: the tag's rule, else the first one added.
    let destinations = WebhooksRepository::list(pool)
        .await
        .map_err(|e| format!("Failed to load destinations: {}", e))?;
    let rule = timeline.tag.as_deref().and_then(|tag| {
        destinations
            .iter()
            .find(|w| w.enabled && w.auto_tag.as_deref().map(|t| t.eq_ignore_ascii_case(tag)).unwrap_or(false))
    });
    let first = destinations.iter().filter(|w| w.enabled).last(); // list() is newest first
    let target = rule.or(first).map(|w| SessionTarget {
        id: w.id.clone(),
        name: w.name.clone().unwrap_or_else(|| w.url.clone()),
    });

    // The recording, allowed for this one file only.
    let audio_path = meeting.folder_path.as_deref().and_then(|folder| {
        let path = crate::audio::retranscription::find_audio_file(std::path::Path::new(folder)).ok()?;
        use tauri::Manager;
        if let Err(e) = app.asset_protocol_scope().allow_file(&path) {
            log::warn!("Could not allow the recording for playback: {}", e);
            return None;
        }
        Some(path.to_string_lossy().to_string())
    });

    Ok(SessionView {
        id: timeline.id,
        title: timeline.title,
        started_at: timeline.started_at,
        duration: timeline.duration,
        languages: timeline.languages,
        tag: timeline.tag,
        rule_destination: rule.map(|w| w.name.clone().unwrap_or_else(|| w.url.clone())),
        send_target: target,
        outcome,
        extras: RecordingExtrasRepository::load(pool, &meeting_id)
            .await
            .map_err(|e| format!("Failed to load notes and markers: {}", e))?,
        calendar_event: crate::database::repositories::recording_extras::CalendarEventLink::load(pool, &meeting_id)
            .await
            .map_err(|e| format!("Failed to load the calendar event: {}", e))?,
        lines,
        speakers,
        audio_bytes: audio_path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()),
        audio_path,
        folder_path: meeting.folder_path.clone(),
        diarization_running: meeting.diarization_status == "running",
    })
}

/// "Add a note" on a saved session.
#[tauri::command]
pub async fn api_add_session_note(
    state: State<'_, AppState>,
    meeting_id: String,
    text: String,
) -> Result<crate::database::repositories::recording_extras::TypedNote, String> {
    if text.trim().is_empty() {
        return Err("The note is empty".to_string());
    }
    RecordingExtrasRepository::add_note(state.db_manager.pool(), &meeting_id, &text)
        .await
        .map_err(|e| format!("Failed to save the note: {}", e))
}

/// A voice, as the Speakers screen lists it.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Voice {
    pub id: String,
    pub name: String,
    /// False while the name is still diarization's placeholder ("Speaker 2").
    pub named: bool,
    pub lines: i64,
    /// Share of the session's talk time (0..1); across all sessions for the
    /// Settings list.
    pub share: f64,
    /// Sessions the voice appears in (Settings list; 1 for a single session).
    pub sessions: i64,
}

/// Diarization names new voices "Speaker 1", "Speaker 2", …
pub fn is_placeholder_name(name: &str) -> bool {
    let name = name.trim();
    name.strip_prefix("Speaker ")
        .map(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase()))
        .unwrap_or(false)
}

async fn voices(pool: &SqlitePool, meeting_id: Option<&str>) -> Result<Vec<Voice>, sqlx::Error> {
    let rows: Vec<(String, String, i64, f64, i64)> = sqlx::query_as(
        "SELECT s.id, s.display_name, COUNT(t.id),
                COALESCE(SUM(COALESCE(t.audio_end_time - t.audio_start_time, t.duration, 0)), 0),
                COUNT(DISTINCT t.meeting_id)
         FROM speakers s JOIN transcripts t ON t.speaker_id = s.id
         WHERE s.id != 'speaker-me' AND (?1 IS NULL OR t.meeting_id = ?1)
         GROUP BY s.id ORDER BY 4 DESC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    let total: f64 = rows.iter().map(|r| r.3.max(0.0)).sum();
    Ok(rows
        .into_iter()
        .map(|(id, name, lines, talk, sessions)| Voice {
            named: !is_placeholder_name(&name),
            id,
            name,
            lines,
            share: if total > 0.0 { talk.max(0.0) / total } else { 0.0 },
            sessions,
        })
        .collect())
}

/// Voices in one session, most talk first (Speakers from the transcript).
#[tauri::command]
pub async fn api_get_session_voices(state: State<'_, AppState>, meeting_id: String) -> Result<Vec<Voice>, String> {
    voices(state.db_manager.pool(), Some(&meeting_id))
        .await
        .map_err(|e| format!("Failed to load speakers: {}", e))
}

/// Every voice across sessions (Settings › Speakers, bulk naming).
#[tauri::command]
pub async fn api_list_voices(state: State<'_, AppState>) -> Result<Vec<Voice>, String> {
    voices(state.db_manager.pool(), None)
        .await
        .map_err(|e| format!("Failed to load speakers: {}", e))
}

/// Names a voice everywhere it appears. An empty name clears it back to a
/// placeholder ("Speaker 3").
#[tauri::command]
pub async fn api_name_voice(state: State<'_, AppState>, speaker_id: String, name: String) -> Result<String, String> {
    if speaker_id == crate::database::repositories::speaker::ME_SPEAKER_ID {
        return Err("The \"Me\" voice keeps its name".to_string());
    }
    let pool = state.db_manager.pool();
    let name = match name.trim() {
        "" => {
            let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speakers WHERE id != 'speaker-me'")
                .fetch_one(pool)
                .await
                .map_err(|e| e.to_string())?;
            format!("Speaker {}", n)
        }
        name => name.to_string(),
    };
    crate::database::repositories::speaker::SpeakersRepository::rename_speaker(pool, &speaker_id, &name)
        .await
        .map_err(|e| format!("Failed to name the speaker: {}", e))?;
    // Giving two voices of one recording the same name says they are one person.
    if !name.starts_with("Speaker ") {
        crate::database::repositories::speaker::SpeakersRepository::merge_same_named_in_shared_meetings(
            pool, &speaker_id, &name,
        )
        .await
        .map_err(|e| format!("Failed to merge the speakers: {}", e))?;
    }
    Ok(name)
}

/// One matching moment: a transcript line (corrections applied) in a session.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moment {
    pub meeting_id: String,
    pub title: String,
    pub started_at: String,
    pub line_id: String,
    pub t: Option<f64>,
    pub text: String,
    pub speaker: Option<String>,
    pub tag: Option<String>,
}

#[derive(sqlx::FromRow)]
struct MomentRow {
    meeting_id: String,
    title: String,
    created_at: chrono::DateTime<chrono::Utc>,
    started_at: Option<String>,
    tag: Option<String>,
    line_id: String,
    t: Option<f64>,
    text: String,
    speaker: Option<String>,
}

/// Search moments. Matching is by words, case-insensitive, on the corrected
/// text; `speaker` / `tag` narrow to a person or tag; `from`/`to` (RFC3339)
/// bound the session start. Newest sessions first, at most `limit` moments.
pub async fn search_moments(
    pool: &SqlitePool,
    query: &str,
    speaker: Option<&str>,
    tag: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    limit: usize,
) -> Result<Vec<Moment>, sqlx::Error> {
    let query = query.trim();
    if query.is_empty() {
        return Ok(vec![]);
    }
    let like = format!("%{}%", query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
    let rows = sqlx::query_as::<_, MomentRow>(
        "SELECT m.id AS meeting_id, m.title, m.created_at, m.started_at, m.tag,
                t.id AS line_id, t.audio_start_time AS t,
                COALESCE(e.text, t.transcript) AS text,
                s.display_name AS speaker
         FROM transcripts t
         JOIN meetings m ON m.id = t.meeting_id
         LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
         LEFT JOIN speakers s ON s.id = COALESCE(e.speaker_id, t.speaker_id)
         WHERE COALESCE(e.text, t.transcript) LIKE ? ESCAPE '\\'
           AND (?2 IS NULL OR s.display_name = ?2 COLLATE NOCASE)
           AND (?3 IS NULL OR m.tag = ?3 COLLATE NOCASE)",
    )
    .bind(&like)
    .bind(speaker)
    .bind(tag)
    .fetch_all(pool)
    .await?;
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc));
    let (from, to) = (from.and_then(parse), to.and_then(parse));
    let mut moments: Vec<(chrono::DateTime<chrono::Utc>, Moment)> = rows
        .into_iter()
        .filter_map(|r| {
            let start = r.started_at.as_deref().and_then(parse).unwrap_or(r.created_at);
            if from.map(|f| start < f).unwrap_or(false) || to.map(|t| start >= t).unwrap_or(false) {
                return None;
            }
            Some((
                start,
                Moment {
                    meeting_id: r.meeting_id,
                    title: r.title,
                    started_at: start.to_rfc3339(),
                    line_id: r.line_id,
                    t: r.t,
                    text: r.text,
                    speaker: r.speaker,
                    tag: r.tag,
                },
            ))
        })
        .collect();
    moments.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.t.partial_cmp(&b.1.t).unwrap_or(std::cmp::Ordering::Equal)));
    Ok(moments.into_iter().take(limit).map(|(_, m)| m).collect())
}

#[tauri::command]
pub async fn api_search_moments(
    state: State<'_, AppState>,
    query: String,
    speaker: Option<String>,
    tag: Option<String>,
    from: Option<String>,
    to: Option<String>,
) -> Result<Vec<Moment>, String> {
    search_moments(
        state.db_manager.pool(),
        &query,
        speaker.as_deref(),
        tag.as_deref(),
        from.as_deref(),
        to.as_deref(),
        100,
    )
    .await
    .map_err(|e| format!("Search failed: {}", e))
}

/// One recorded session on the Home timeline.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSession {
    pub id: String,
    pub title: String,
    /// RFC3339; the real recording start where known, else when it was saved.
    pub started_at: String,
    /// RFC3339 recording end, if known.
    pub ended_at: Option<String>,
    /// Seconds.
    pub duration: Option<f64>,
    /// ISO 639-1 codes, in order. Empty until per-line language is stored.
    pub languages: Vec<String>,
    pub tag: Option<String>,
    /// The one status word, or none: "sent" | "watch" | "imported" | "partial" | "writing" | "new".
    pub status: Option<&'static str>,
}

#[derive(sqlx::FromRow)]
struct TimelineRow {
    id: String,
    title: String,
    created_at: chrono::DateTime<chrono::Utc>,
    started_at: Option<String>,
    ended_at: Option<String>,
    tag: Option<String>,
    opened_at: Option<String>,
    source: String,
    diarization_status: String,
    summary_status: Option<String>,
    /// A written outcome is stored, even if the latest rewrite failed.
    has_result: bool,
    last_line_end: Option<f64>,
    sent: bool,
}

/// Picks the Home row's status word. "Writing…" while the transcript or the
/// outcome is still being produced; "Partial" when writing the outcome failed
/// and there is no earlier outcome to fall back on (audio and transcript are kept); "Sent" once any destination has it; "New"
/// for a written outcome nobody has opened yet; "Imported" for an imported
/// file (in place of "New").
fn status_word(row: &TimelineRow) -> Option<&'static str> {
    let summary = row.summary_status.as_deref();
    if matches!(summary, Some("PENDING")) || row.diarization_status == "running" {
        return Some("writing");
    }
    if matches!(summary, Some("failed") | Some("cancelled")) && !row.has_result {
        return Some("partial");
    }
    if row.sent {
        return Some("sent");
    }
    if row.source == crate::watch_capture::SOURCE_WATCH {
        return Some("watch");
    }
    if row.source == "import" {
        return Some("imported");
    }
    if matches!(summary, Some("completed")) && row.opened_at.is_none() {
        return Some("new");
    }
    None
}

pub async fn load_timeline(pool: &SqlitePool) -> Result<Vec<TimelineSession>, sqlx::Error> {
    load_timeline_for(pool, None).await
}

/// The timeline, or just one session of it. Opening a session needs only its own row, so it
/// must not pay for every meeting's last-line and delivery lookups.
async fn load_timeline_for(pool: &SqlitePool, only: Option<&str>) -> Result<Vec<TimelineSession>, sqlx::Error> {
    let rows = sqlx::query_as::<_, TimelineRow>(
        "SELECT m.id, m.title, m.created_at, m.started_at, m.ended_at, m.tag, m.opened_at,
                m.source, m.diarization_status,
                sp.status AS summary_status,
                (sp.result IS NOT NULL AND sp.result != '') AS has_result,
                (SELECT MAX(t.audio_end_time) FROM transcripts t WHERE t.meeting_id = m.id) AS last_line_end,
                EXISTS (
                    SELECT 1 FROM webhook_deliveries d
                    WHERE d.meeting_id = m.id AND d.status = 'success'
                      AND d.event_type IN ('outcome.created', 'outcome.updated')
                ) AS sent
         FROM meetings m
         LEFT JOIN summary_processes sp ON sp.meeting_id = m.id
         WHERE (?1 IS NULL OR m.id = ?1)",
    )
    .bind(only)
    .fetch_all(pool)
    .await?;

    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&chrono::Utc));
    let mut sessions: Vec<(chrono::DateTime<chrono::Utc>, TimelineSession)> = rows
        .into_iter()
        .map(|row| {
            let start = row.started_at.as_deref().and_then(parse).unwrap_or(row.created_at);
            let end = row.ended_at.as_deref().and_then(parse);
            let duration = end
                .map(|e| (e - start).num_milliseconds() as f64 / 1000.0)
                .filter(|d| *d > 0.0)
                .or(row.last_line_end);
            let status = status_word(&row);
            (
                start,
                TimelineSession {
                    id: row.id,
                    title: row.title,
                    started_at: start.to_rfc3339(),
                    ended_at: end.map(|e| e.to_rfc3339()),
                    duration,
                    languages: vec![],
                    tag: row.tag,
                    status,
                },
            )
        })
        .collect();
    sessions.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(sessions.into_iter().map(|(_, s)| s).collect())
}

/// Every recorded session, newest first, with what the Home row shows.
#[tauri::command]
pub async fn api_get_timeline(state: State<'_, AppState>) -> Result<Vec<TimelineSession>, String> {
    load_timeline(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to load sessions: {}", e))
}

/// Records that the user opened a session (clears its "New" status). Only
/// the first open is kept.
#[tauri::command]
pub async fn api_mark_meeting_opened(state: State<'_, AppState>, meeting_id: String) -> Result<(), String> {
    sqlx::query("UPDATE meetings SET opened_at = ? WHERE id = ? AND opened_at IS NULL")
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(&meeting_id)
        .execute(state.db_manager.pool())
        .await
        .map_err(|e| format!("Failed to mark the session opened: {}", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use chrono::Utc;

    async fn meeting(pool: &SqlitePool, id: &str, started: &str, ended: Option<&str>) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("Meeting {id}"))
        .bind(Utc::now())
        .bind(Utc::now())
        .bind(started)
        .bind(ended)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn summary(pool: &SqlitePool, id: &str, status: &str) {
        sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(status)
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn newest_first_with_duration_and_status_words() {
        let pool = test_pool().await;
        meeting(&pool, "old", "2026-07-17T14:00:00+00:00", Some("2026-07-17T14:44:00+00:00")).await;
        meeting(&pool, "new", "2026-07-28T14:02:00+00:00", Some("2026-07-28T14:50:00+00:00")).await;
        meeting(&pool, "writing", "2026-07-28T09:30:00+00:00", None).await;
        meeting(&pool, "failed", "2026-07-27T15:20:00+00:00", None).await;
        summary(&pool, "new", "completed").await;
        summary(&pool, "old", "completed").await;
        summary(&pool, "writing", "PENDING").await;
        summary(&pool, "failed", "failed").await;
        sqlx::query("UPDATE meetings SET opened_at = '2026-07-17T15:00:00+00:00' WHERE id = 'old'")
            .execute(&pool)
            .await
            .unwrap();

        let t = load_timeline(&pool).await.unwrap();

        let ids: Vec<&str> = t.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["new", "writing", "failed", "old"]);
        assert_eq!(t[0].duration, Some(2880.0));
        assert_eq!(t[0].status, Some("new"));
        assert_eq!(t[1].status, Some("writing"));
        assert_eq!(t[2].status, Some("partial"));
        assert_eq!(t[3].status, None);
    }

    #[tokio::test]
    async fn outcome_input_has_stamps_speakers_corrections_and_notes() {
        use crate::database::repositories::recording_extras::{RecordingExtras, TypedNote};
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('l1', 'm1', 'Vi skærer.', 'x', 1.0, 's1'), ('l2', 'm1', 'Lock the scope.', 'x', 74.0, NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        TranscriptEditsRepository::set(&pool, "m1", "l2", Some("Let's lock the scope."), None).await.unwrap();
        RecordingExtrasRepository::save(
            &pool,
            "m1",
            &RecordingExtras { notes: vec![TypedNote { t: 252.0, text: "QA week".into() }], ..Default::default() },
        )
        .await
        .unwrap();

        assert_eq!(
            outcome_input_text(&pool, "m1").await.unwrap(),
            "[00:01] Mette: Vi skærer.\n[01:14] Let's lock the scope.\n\nNotes typed during the meeting:\n[04:12] QA week"
        );
    }

    #[tokio::test]
    async fn an_imported_file_reads_imported_until_sent() {
        let pool = test_pool().await;
        meeting(&pool, "i1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("UPDATE meetings SET source = 'import' WHERE id = 'i1'").execute(&pool).await.unwrap();
        summary(&pool, "i1", "completed").await;
        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("imported"));
    }

    #[tokio::test]
    async fn a_watch_recording_reads_watch_until_sent() {
        let pool = test_pool().await;
        meeting(&pool, "w1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query("UPDATE meetings SET source = 'watch' WHERE id = 'w1'").execute(&pool).await.unwrap();
        summary(&pool, "w1", "completed").await;
        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("watch"));
    }

    async fn line_with_uncertain_word(pool: &SqlitePool) {
        meeting(pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES ('l1', 'm1', 'We signed with Bergmann today.', 'x', 1.0, 0.41, 'Bergmann', 15, 23)",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_correction_the_user_asked_to_learn_reaches_the_vocabulary() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergman & Co today.", true).await;
        let terms = DictionaryRepository::list_all(&pool).await.unwrap();
        assert_eq!(terms.len(), 1);
        assert_eq!(terms[0].term, "Bergman & Co");
        assert_eq!(terms[0].misheard.as_deref(), Some("Bergmann"));
    }

    #[tokio::test]
    async fn learning_on_its_own_only_takes_proper_noun_like_words() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        // Lowercase word swap: not learned automatically.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergmann tomorrow.", false).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().is_empty());
        // The same swap when the user asked for it: learned.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergmann tomorrow.", true).await;
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap()[0].term, "tomorrow");
        // A proper noun is learned automatically.
        learn_from_line_edit(&pool, "m1", "l1", "We signed with Bergman today.", false).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().iter().any(|t| t.term == "Bergman"));
    }

    #[tokio::test]
    async fn a_line_that_is_gone_teaches_nothing() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        learn_from_line_edit(&pool, "m1", "missing", "Anything Else", true).await;
        learn_from_line_edit(&pool, "other", "l1", "Anything Else", true).await;
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_corrected_line_is_not_low_confidence_but_keeps_its_score() {
        use crate::database::repositories::transcript_confidence::{for_meeting, line_view};
        let pool = test_pool().await;
        line_with_uncertain_word(&pool).await;
        let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(&pool, "m1")
            .await
            .unwrap();
        let scores = for_meeting(&pool, "m1").await.unwrap();

        let before = crate::database::repositories::transcript_edit::apply_edits(&lines, &[]);
        let view = line_view(scores.get("l1"), &lines[0].transcript, &before[0].text, before[0].edited);
        assert!(view.low_confidence);
        assert_eq!(view.uncertain_word.as_deref(), Some("Bergmann"));

        TranscriptEditsRepository::set(&pool, "m1", "l1", Some("We signed with Bergman & Co today."), None)
            .await
            .unwrap();
        let edits = TranscriptEditsRepository::list_for_meeting(&pool, "m1").await.unwrap();
        let after = crate::database::repositories::transcript_edit::apply_edits(&lines, &edits);
        let view = line_view(scores.get("l1"), &lines[0].transcript, &after[0].text, after[0].edited);
        assert!(after[0].edited);
        assert!(!view.low_confidence);
        assert_eq!(view.confidence, Some(0.41));
    }

    #[test]
    fn placeholder_names() {
        assert!(is_placeholder_name("Speaker 2"));
        assert!(is_placeholder_name("Speaker A"));
        assert!(!is_placeholder_name("Mette"));
        assert!(!is_placeholder_name("Speaker"));
        assert!(!is_placeholder_name("Speaker Anders"));
    }

    #[tokio::test]
    async fn voices_are_ranked_by_talk_time_per_session_and_overall() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        meeting(&pool, "m2", "2026-07-29T14:02:00+00:00", None).await;
        for (id, name) in [("s1", "Mette"), ("s2", "Speaker 2")] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, ?, ?)")
                .bind(id).bind(name).bind(Utc::now()).bind(Utc::now())
                .execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES
             ('a', 'm1', 'x', 't', 0, 30, 's1'), ('b', 'm1', 'y', 't', 30, 40, 's2'), ('c', 'm2', 'z', 't', 0, 5, 's2')",
        )
        .execute(&pool)
        .await
        .unwrap();

        let v = voices(&pool, Some("m1")).await.unwrap();
        assert_eq!(v[0].name, "Mette");
        assert!(v[0].named);
        assert!((v[0].share - 0.75).abs() < 1e-9);
        assert!(!v[1].named);

        let all = voices(&pool, None).await.unwrap();
        let s2 = all.iter().find(|x| x.id == "s2").unwrap();
        assert_eq!((s2.lines, s2.sessions), (2, 2));
    }

    #[tokio::test]
    async fn moments_match_corrected_text_and_filters() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        meeting(&pool, "m2", "2026-06-12T13:00:00+00:00", None).await;
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(Utc::now()).bind(Utc::now()).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('a', 'm1', 'Move the launch to the 12th', 't', 1274, 's1'),
             ('b', 'm2', 'launch plan', 't', 10, NULL),
             ('c', 'm1', 'Lunch?', 't', 20, NULL)",
        )
        .execute(&pool).await.unwrap();
        TranscriptEditsRepository::set(&pool, "m1", "c", Some("Launch lunch"), None).await.unwrap();
        crate::database::repositories::tag::TagsRepository::set_meeting_tag(&pool, "m2", Some("Roadmap")).await.unwrap();

        let all = search_moments(&pool, "LAUNCH", None, None, None, None, 10).await.unwrap();
        assert_eq!(all.iter().map(|m| m.line_id.as_str()).collect::<Vec<_>>(), vec!["c", "a", "b"]);

        let mette = search_moments(&pool, "launch", Some("mette"), None, None, None, 10).await.unwrap();
        assert_eq!(mette.len(), 1);
        assert_eq!(mette[0].speaker.as_deref(), Some("Mette"));

        let tagged = search_moments(&pool, "launch", None, Some("roadmap"), None, None, 10).await.unwrap();
        assert_eq!(tagged.iter().map(|m| m.line_id.as_str()).collect::<Vec<_>>(), vec!["b"]);

        let july = search_moments(&pool, "launch", None, None, Some("2026-07-01T00:00:00Z"), Some("2026-08-01T00:00:00Z"), 10)
            .await
            .unwrap();
        assert_eq!(july.len(), 2);

        assert!(search_moments(&pool, "  ", None, None, None, None, 10).await.unwrap().is_empty());
        assert!(search_moments(&pool, "100%", None, None, None, None, 10).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_delivered_outcome_reads_sent() {
        let pool = test_pool().await;
        meeting(&pool, "m1", "2026-07-28T14:02:00+00:00", None).await;
        summary(&pool, "m1", "completed").await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();
        let d = WebhookDeliveriesRepository::create_pending_for_meeting(&pool, &hook.id, "outcome.created", "{}", "metadata_only", Some("m1"))
            .await
            .unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &d.id, "success", 1, None, None, Some(200), None)
            .await
            .unwrap();

        assert_eq!(load_timeline(&pool).await.unwrap()[0].status, Some("sent"));
    }
}
