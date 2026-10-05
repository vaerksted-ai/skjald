//! The Home timeline: every recorded session, newest first, with the one status word its row shows.

use serde::Serialize;
use sqlx::SqlitePool;

/// `meetings.source` for a session recorded on the Apple Watch.
pub const SOURCE_WATCH: &str = "watch";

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
    if row.source == SOURCE_WATCH {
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
pub async fn load_timeline_for(pool: &SqlitePool, only: Option<&str>) -> Result<Vec<TimelineSession>, sqlx::Error> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> TimelineRow {
        TimelineRow {
            id: "m".into(),
            title: "t".into(),
            created_at: chrono::Utc::now(),
            started_at: None,
            ended_at: None,
            tag: None,
            opened_at: None,
            source: "recording".into(),
            diarization_status: "done".into(),
            summary_status: Some("completed".into()),
            has_result: true,
            last_line_end: None,
            sent: false,
        }
    }

    #[test]
    fn unopened_outcome_is_new() {
        assert_eq!(status_word(&row()), Some("new"));
    }

    #[test]
    fn pending_summary_is_writing_even_if_sent() {
        let mut r = row();
        r.summary_status = Some("PENDING".into());
        r.sent = true;
        assert_eq!(status_word(&r), Some("writing"));
    }

    #[test]
    fn failed_without_result_is_partial() {
        let mut r = row();
        r.summary_status = Some("failed".into());
        r.has_result = false;
        assert_eq!(status_word(&r), Some("partial"));
    }

    #[test]
    fn watch_and_import_sources_label_unsent_rows() {
        let mut r = row();
        r.source = SOURCE_WATCH.into();
        assert_eq!(status_word(&r), Some("watch"));
        r.source = "import".into();
        assert_eq!(status_word(&r), Some("imported"));
    }

    #[test]
    fn opened_outcome_has_no_status() {
        let mut r = row();
        r.opened_at = Some("2026-01-01T00:00:00Z".into());
        assert_eq!(status_word(&r), None);
    }
}
