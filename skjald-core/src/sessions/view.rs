//! Everything the Session screen shows (design handoff section 7).

use super::outcome::{load_outcome, split_owner, split_timestamp};
use super::ticks::{item_key, load_ticks};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::recording_extras::{CalendarEventLink, RecordingExtras, RecordingExtrasRepository};
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::database::repositories::transcript_confidence;
use crate::database::repositories::transcript_edit::{apply_edits, TranscriptEditsRepository};
use crate::database::repositories::webhook::WebhooksRepository;
use crate::timeline::load_timeline_for;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;

/// An outcome item with the moment it refers to, when the model gave one.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OutcomeItem {
    /// A stable key derived from `text` (`ticks::item_key`): the same item in a rewritten
    /// outcome has the same id, so a tick follows it; an item whose text changed is new.
    pub id: String,
    pub t: Option<f64>,
    pub text: String,
    /// Who the task is for, when the write-up named one (actions only).
    pub owner: Option<String>,
    /// Ticked off (actions only; always false on a decision).
    pub done: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SummaryGroup {
    pub heading: Option<String>,
    pub items: Vec<OutcomeItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionOutcome {
    /// Summary status: "completed", "pending", "failed", "cancelled", or "none".
    pub status: String,
    pub summary: String,
    /// The summary as topic groups with stamped bullets; empty when it is a paragraph.
    pub sections: Vec<SummaryGroup>,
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub id: String,
    pub title: String,
    pub started_at: String,
    pub duration: Option<f64>,
    pub languages: Vec<String>,
    pub tag: Option<String>,
    /// Where the outcome was written: "device" | "cloud", or None when unknown (older meetings,
    /// no outcome yet). The header's ON DEVICE / CLOUD tag; nothing is shown for None.
    pub processed_on: Option<String>,
    /// The destination the tag sends to on its own, if any.
    pub rule_destination: Option<String>,
    /// What "Send to <destination>" targets: the tag's rule, else the first destination.
    pub send_target: Option<SessionTarget>,
    pub outcome: SessionOutcome,
    pub extras: RecordingExtras,
    /// The calendar event this was recorded for, when it was started from one.
    pub calendar_event: Option<CalendarEventLink>,
    pub lines: Vec<SessionLine>,
    /// How many words the person has corrected in this meeting's transcript (what each corrected line
    /// changed, added up). 0 when nothing was corrected; speaker-only corrections count nothing.
    pub corrected_words: u32,
    pub speakers: Vec<SessionSpeaker>,
    /// Voices heard on the call track before the invitee cap. None without a call track.
    pub call_voices: Option<i64>,
    /// The recording on disk. A host that plays it through a scope (Tauri's asset protocol)
    /// allows it before handing this to the UI.
    pub audio_path: Option<String>,
    pub audio_bytes: Option<u64>,
    /// The session's folder (transcribe again, open in Finder).
    pub folder_path: Option<String>,
    /// Speaker separation is running for this session.
    pub diarization_running: bool,
    /// Professional use: the "Person or case". Empty while the switch is off.
    pub subject: Option<String>,
    /// Professional use: when the write-up was marked Reviewed. Empty while the switch is off or the write-up is a draft.
    pub reviewed_at: Option<String>,
    /// Professional use: the meeting is marked sensitive. False while the switch is off.
    pub sensitive: bool,
}

pub async fn get_session(pool: &SqlitePool, meeting_id: &str) -> Result<SessionView, String> {
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .ok_or_else(|| "Session not found".to_string())?;
    let timeline = load_timeline_for(pool, Some(meeting_id))
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .into_iter()
        .next()
        .ok_or_else(|| "Session not found".to_string())?;

    // Outcome.
    let process = SummaryProcessesRepository::get_summary_data(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load the outcome: {}", e))?;
    let status = process.as_ref().map(|p| p.status.to_lowercase()).unwrap_or_else(|| "none".into());
    let content = load_outcome(pool, meeting_id).await?.unwrap_or_default();
    let ticks = load_ticks(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load the to-do ticks: {}", e))?;
    let items = |list: Vec<String>| {
        list.into_iter()
            .map(|item| {
                let (t, text) = split_timestamp(&item);
                OutcomeItem { id: item_key(&text), t, text, owner: None, done: false }
            })
            .collect::<Vec<_>>()
    };
    // An action's key is the task's text alone (owner split off), as `ticks::action_key` does.
    let with_owners = |list: Vec<OutcomeItem>| {
        list.into_iter()
            .map(|item| {
                let (text, owner) = split_owner(&item.text);
                let id = item_key(&text);
                let done = ticks.contains(&id);
                OutcomeItem { id, t: item.t, text, owner, done }
            })
            .collect::<Vec<_>>()
    };
    let outcome = SessionOutcome {
        status,
        summary: content.summary,
        sections: content
            .sections
            .into_iter()
            .map(|g| SummaryGroup { heading: g.heading, items: items(g.bullets) })
            .collect(),
        decisions: items(content.decisions),
        actions: with_owners(items(content.actions)),
        error: process.and_then(|p| p.error),
    };

    // Transcript with corrections and speaker names.
    let lines = MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript: {}", e))?;
    let ends: HashMap<String, Option<f64>> = lines.iter().map(|l| (l.id.clone(), l.audio_end_time)).collect();
    let originals: HashMap<String, String> = lines.iter().map(|l| (l.id.clone(), l.transcript.clone())).collect();
    let confidences = transcript_confidence::for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript confidence: {}", e))?;
    let edits = TranscriptEditsRepository::list_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript corrections: {}", e))?;
    let resolved = apply_edits(&lines, &edits);
    let mut speaker_ids: Vec<String> = Vec::new();
    for id in resolved.iter().filter_map(|l| l.speaker_id.clone()) {
        if !speaker_ids.contains(&id) {
            speaker_ids.push(id);
        }
    }
    let names: HashMap<String, String> = SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids)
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
            let view = transcript_confidence::line_view(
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

    let audio_path = meeting.folder_path.as_deref().and_then(|folder| {
        crate::audio_files::find_audio_file(std::path::Path::new(folder))
            .ok()
            .map(|p| p.to_string_lossy().to_string())
    });

    Ok(SessionView {
        id: timeline.id,
        title: timeline.title,
        started_at: timeline.started_at,
        duration: timeline.duration,
        languages: timeline.languages,
        tag: timeline.tag,
        processed_on: timeline.processed_on,
        rule_destination: rule.map(|w| w.name.clone().unwrap_or_else(|| w.url.clone())),
        send_target: target,
        outcome,
        extras: RecordingExtrasRepository::load(pool, meeting_id)
            .await
            .map_err(|e| format!("Failed to load notes and markers: {}", e))?,
        calendar_event: CalendarEventLink::load(pool, meeting_id)
            .await
            .map_err(|e| format!("Failed to load the calendar event: {}", e))?,
        lines,
        corrected_words: crate::dictionary::corrected_word_count(pool, meeting_id).await as u32,
        speakers,
        call_voices: sqlx::query_scalar::<_, Option<i64>>("SELECT call_voices FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Failed to load the call voice count: {}", e))?
            .flatten(),
        audio_bytes: audio_path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()),
        audio_path,
        folder_path: meeting.folder_path.clone(),
        diarization_running: meeting.diarization_status == "running",
        subject: timeline.subject,
        reviewed_at: timeline.reviewed_at,
        sensitive: timeline.sensitive,
    })
}
