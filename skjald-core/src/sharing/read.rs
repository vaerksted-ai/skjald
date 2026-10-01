//! The reads sharing needs: a session's metadata, lines, speaker names, written outcome and
//! corrections.
//!
//! These are the same queries the Tauri crate's `MeetingsRepository`, `SpeakersRepository`,
//! `SummaryProcessesRepository` and `TranscriptEditsRepository` run. Those repositories are
//! still in the Tauri crate (other workstreams move them), so sharing keeps its own read-only
//! copies here rather than reaching into them. When those repositories reach the core,
//! point these at them and delete the duplicates.

use crate::database::models::{MeetingModel, Speaker, SummaryProcess, Transcript, TranscriptEdit};
use sqlx::{Error as SqlxError, SqlitePool};
use std::collections::HashMap;

/// A meeting's metadata, without its lines.
pub async fn meeting_metadata(pool: &SqlitePool, meeting_id: &str) -> Result<Option<MeetingModel>, SqlxError> {
    if meeting_id.trim().is_empty() {
        return Err(SqlxError::Protocol("meeting_id cannot be empty".to_string()));
    }
    sqlx::query_as(
        "SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, tag FROM meetings WHERE id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
}

/// Every original line of a meeting, in audio order.
pub async fn all_transcripts(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<Transcript>, SqlxError> {
    sqlx::query_as::<_, Transcript>("SELECT * FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time ASC")
        .bind(meeting_id)
        .fetch_all(pool)
        .await
}

pub async fn speakers_by_ids(pool: &SqlitePool, ids: &[String]) -> Result<Vec<Speaker>, SqlxError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = ids.iter().map(|_| "?").collect::<Vec<_>>().join(", ");
    let query = format!("SELECT * FROM speakers WHERE id IN ({})", placeholders);
    let mut q = sqlx::query_as::<_, Speaker>(&query);
    for id in ids {
        q = q.bind(id);
    }
    q.fetch_all(pool).await
}

/// The stored outcome process (its `result` is kept across a failed or running rewrite).
pub async fn summary_process(pool: &SqlitePool, meeting_id: &str) -> Result<Option<SummaryProcess>, SqlxError> {
    sqlx::query_as::<_, SummaryProcess>("SELECT * FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
}

pub async fn edits_for_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<TranscriptEdit>, SqlxError> {
    sqlx::query_as::<_, TranscriptEdit>("SELECT * FROM transcript_edits WHERE meeting_id = ? ORDER BY created_at ASC")
        .bind(meeting_id)
        .fetch_all(pool)
        .await
}

/// A transcript line with its correction applied.
#[derive(Debug, Clone)]
pub struct ResolvedLine {
    pub id: String,
    pub t: Option<f64>,
    pub speaker_id: Option<String>,
    pub text: String,
    pub edited: bool,
}

/// Applies the correction overlay to `lines` (in their given order).
pub fn apply_edits(lines: &[Transcript], edits: &[TranscriptEdit]) -> Vec<ResolvedLine> {
    let by_line: HashMap<&str, &TranscriptEdit> = edits.iter().map(|e| (e.line_id.as_str(), e)).collect();
    lines
        .iter()
        .map(|line| {
            let edit = by_line.get(line.id.as_str());
            ResolvedLine {
                id: line.id.clone(),
                t: line.audio_start_time,
                speaker_id: edit.and_then(|e| e.speaker_id.clone()).or_else(|| line.speaker_id.clone()),
                text: edit.and_then(|e| e.text.clone()).unwrap_or_else(|| line.transcript.clone()),
                edited: edit.is_some(),
            }
        })
        .collect()
}
