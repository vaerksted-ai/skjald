//! The Home timeline: every recorded session, newest first, with what its row shows: where it
//! came from, where its outcome was written, its state, and the last destination it was sent to.

use serde::Serialize;
use sqlx::SqlitePool;

/// `meetings.source` for a session recorded on the Apple Watch.
pub const SOURCE_WATCH: &str = "watch";
/// `meetings.source` for a file brought in through Import.
pub const SOURCE_IMPORT: &str = "import";

/// Where an outcome was written (`meetings.processed_on`). Recorded by the two outcome writers
/// (`outcome.rs` on the device, `cloud::run::store_outcome` for Skjald Cloud) the moment a
/// write-up is stored, so the Home row and the Session tag say what happened, not what was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessedOn {
    Device,
    Cloud,
}

impl ProcessedOn {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcessedOn::Device => "device",
            ProcessedOn::Cloud => "cloud",
        }
    }
}

/// Stores where `meeting_id`'s outcome was just written. A meeting that never gets here keeps
/// NULL (nothing to show), which is also every meeting from before the column existed.
pub async fn record_processed_on(pool: &SqlitePool, meeting_id: &str, on: ProcessedOn) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE meetings SET processed_on = ? WHERE id = ?")
        .bind(on.as_str())
        .bind(meeting_id)
        .execute(pool)
        .await?;
    Ok(())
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
    /// Kept for the Tauri app; it mixes where a session came from with its state, so new code
    /// reads `source`, `state`, `processed_on` and `last_sent_to` instead.
    pub status: Option<&'static str>,
    /// Where the session came from: "recording" | "import" | "watch".
    pub source: String,
    /// What is happening to it, or none: "writing" | "partial" | "sent" | "imported" | "ready".
    /// None when there is no outcome yet and nothing is being written.
    pub state: Option<&'static str>,
    /// Where the outcome was written: "device" | "cloud". None for meetings from before this was
    /// recorded and for meetings with no outcome; the UI shows nothing rather than guess.
    pub processed_on: Option<String>,
    /// The destination of the latest successful outcome delivery, by name ("SENT TO Notion").
    pub last_sent_to: Option<String>,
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
    processed_on: Option<String>,
    last_sent_to: Option<String>,
    /// `meetings.transcription_language`: "da", or "da,en" when auto-detect heard several.
    transcription_language: Option<String>,
}

/// The codes in `meetings.transcription_language`, in the order they were heard; empty when not known.
fn spoken_languages(stored: Option<&str>) -> Vec<String> {
    stored
        .map(|s| s.split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect())
        .unwrap_or_default()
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

/// The state the Home row's meta line shows, separate from the source. "Writing" while the
/// transcript or the outcome is being produced; "Partial" (UNFINISHED) when writing failed with
/// nothing to fall back on; "Sent" once a destination has the outcome; "Imported" for an import
/// whose write-up is done; "Ready" (WRITE-UP READY) for any other stored outcome, opened or not.
/// None when there is no outcome yet and nothing is running: the row then shows no state.
fn state_word(row: &TimelineRow) -> Option<&'static str> {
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
    if !row.has_result {
        return None;
    }
    if row.source == SOURCE_IMPORT {
        return Some("imported");
    }
    Some("ready")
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
                ) AS sent,
                m.processed_on,
                (SELECT COALESCE(w.name, w.url) FROM webhook_deliveries d
                    JOIN webhooks w ON w.id = d.webhook_id
                    WHERE d.meeting_id = m.id AND d.status = 'success'
                      AND d.event_type IN ('outcome.created', 'outcome.updated')
                    ORDER BY d.delivered_at DESC, d.updated_at DESC
                    LIMIT 1) AS last_sent_to,
                m.transcription_language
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
            let state = state_word(&row);
            (
                start,
                TimelineSession {
                    id: row.id,
                    title: row.title,
                    started_at: start.to_rfc3339(),
                    ended_at: end.map(|e| e.to_rfc3339()),
                    duration,
                    languages: spoken_languages(row.transcription_language.as_deref()),
                    tag: row.tag,
                    status,
                    source: row.source,
                    state,
                    processed_on: row.processed_on,
                    last_sent_to: row.last_sent_to,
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
            processed_on: None,
            last_sent_to: None,
            transcription_language: None,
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

    #[test]
    fn a_stored_outcome_is_ready_whether_or_not_it_was_opened() {
        let mut r = row();
        assert_eq!(state_word(&r), Some("ready"));
        r.opened_at = Some("2026-01-01T00:00:00Z".into());
        assert_eq!(state_word(&r), Some("ready"));
    }

    #[test]
    fn no_outcome_and_nothing_running_has_no_state() {
        let mut r = row();
        r.summary_status = None;
        r.has_result = false;
        assert_eq!(state_word(&r), None);
        // A failed attempt that kept an earlier outcome is still ready.
        r.summary_status = Some("failed".into());
        r.has_result = true;
        assert_eq!(state_word(&r), Some("ready"));
    }

    #[test]
    fn state_precedence_is_writing_partial_sent_then_imported_or_ready() {
        let mut r = row();
        r.source = SOURCE_IMPORT.into();
        assert_eq!(state_word(&r), Some("imported"));
        r.sent = true;
        assert_eq!(state_word(&r), Some("sent"));
        r.summary_status = Some("failed".into());
        r.has_result = false;
        assert_eq!(state_word(&r), Some("partial"));
        r.summary_status = Some("PENDING".into());
        assert_eq!(state_word(&r), Some("writing"));
        // A watch take is a source, never a state: its row shows WATCH in the origin slot.
        let mut w = row();
        w.source = SOURCE_WATCH.into();
        assert_eq!(state_word(&w), Some("ready"));
        assert_eq!(w.source, "watch");
    }

    async fn meeting(pool: &SqlitePool, id: &str, source: &str) {
        let now = chrono::Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, source) VALUES (?, ?, ?, ?, ?)")
            .bind(id)
            .bind(id)
            .bind(now)
            .bind(now)
            .bind(source)
            .execute(pool)
            .await
            .unwrap();
    }

    async fn completed(pool: &SqlitePool, id: &str) {
        let now = chrono::Utc::now();
        sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES (?, 'completed', ?, ?, '{\"markdown\":\"x\"}')")
            .bind(id)
            .bind(now)
            .bind(now)
            .execute(pool)
            .await
            .unwrap();
    }

    #[test]
    fn spoken_languages_reads_the_stored_codes() {
        assert_eq!(spoken_languages(None), Vec::<String>::new());
        assert_eq!(spoken_languages(Some("")), Vec::<String>::new());
        assert_eq!(spoken_languages(Some("da")), vec!["da"]);
        assert_eq!(spoken_languages(Some("da, EN")), vec!["da", "en"]);
    }

    #[tokio::test]
    async fn the_row_carries_the_language_the_engine_read_the_meeting_in() {
        let pool = crate::test_support::test_pool().await;
        meeting(&pool, "a", "recording").await;
        meeting(&pool, "b", "recording").await;
        sqlx::query("UPDATE meetings SET transcription_language = 'da' WHERE id = 'a'").execute(&pool).await.unwrap();
        let t = load_timeline(&pool).await.unwrap();
        assert_eq!(t.iter().find(|s| s.id == "a").unwrap().languages, vec!["da"]);
        assert!(t.iter().find(|s| s.id == "b").unwrap().languages.is_empty());
    }

    #[tokio::test]
    async fn processed_on_is_recorded_and_read_back_and_absent_for_older_meetings() {
        let pool = crate::test_support::test_pool().await;
        meeting(&pool, "before", "recording").await;
        meeting(&pool, "device", "recording").await;
        meeting(&pool, "cloud", "import").await;
        for id in ["before", "device", "cloud"] {
            completed(&pool, id).await;
        }
        record_processed_on(&pool, "device", ProcessedOn::Device).await.unwrap();
        record_processed_on(&pool, "cloud", ProcessedOn::Cloud).await.unwrap();

        let t = load_timeline(&pool).await.unwrap();
        let by = |id: &str| t.iter().find(|s| s.id == id).unwrap();
        assert_eq!(by("before").processed_on, None);
        assert_eq!(by("before").state, Some("ready"));
        assert_eq!(by("device").processed_on.as_deref(), Some("device"));
        assert_eq!(by("cloud").processed_on.as_deref(), Some("cloud"));
        assert_eq!(by("cloud").source, "import");
        assert_eq!(by("cloud").state, Some("imported"));
        assert_eq!(by("cloud").status, Some("imported"));
        assert!(t.iter().all(|s| s.last_sent_to.is_none()));
    }

    #[tokio::test]
    async fn last_sent_to_names_the_latest_successful_delivery() {
        use crate::database::repositories::webhook::WebhooksRepository;
        use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
        let pool = crate::test_support::test_pool().await;
        meeting(&pool, "m1", "recording").await;
        completed(&pool, "m1").await;
        let notion = WebhooksRepository::create_destination(&pool, "Notion", "https://n.test/h", None, false, true).await.unwrap();
        let slack = WebhooksRepository::create_destination(&pool, "Slack", "https://s.test/h", None, false, true).await.unwrap();

        // A failed delivery names nothing.
        let failed = WebhookDeliveriesRepository::create_pending_for_meeting(&pool, &slack.id, "outcome.created", "{}", "metadata_only", Some("m1")).await.unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &failed.id, "failed", 1, None, Some("500"), Some(500), None).await.unwrap();
        let t = load_timeline(&pool).await.unwrap();
        assert_eq!(t[0].last_sent_to, None);
        assert_eq!(t[0].state, Some("ready"));

        let first = WebhookDeliveriesRepository::create_pending_for_meeting(&pool, &notion.id, "outcome.created", "{}", "metadata_only", Some("m1")).await.unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &first.id, "success", 1, None, None, Some(200), None).await.unwrap();
        let t = load_timeline(&pool).await.unwrap();
        assert_eq!(t[0].last_sent_to.as_deref(), Some("Notion"));
        assert_eq!(t[0].state, Some("sent"));
        assert_eq!(t[0].status, Some("sent"));

        // Sent again, elsewhere: the newest success wins.
        sqlx::query("UPDATE webhook_deliveries SET delivered_at = '2000-01-01T00:00:00+00:00', updated_at = '2000-01-01T00:00:00+00:00' WHERE id = ?")
            .bind(&first.id)
            .execute(&pool)
            .await
            .unwrap();
        let second = WebhookDeliveriesRepository::create_pending_for_meeting(&pool, &slack.id, "outcome.updated", "{}", "metadata_only", Some("m1")).await.unwrap();
        WebhookDeliveriesRepository::record_attempt(&pool, &second.id, "success", 1, None, None, Some(200), None).await.unwrap();
        let t = load_timeline(&pool).await.unwrap();
        assert_eq!(t[0].last_sent_to.as_deref(), Some("Slack"));
    }
}
