//! Saving a finished take as a meeting row with its transcript, markers, notes and consent record.
//!
//! The Tauri app does this from the webview after Stop (`api_save_transcript`, then
//! `api_save_recording_extras`); the native engine does it in one place, in one transaction for
//! the meeting and its lines. The SQL for the rows is the same as
//! `TranscriptsRepository::save_transcript`.

use chrono::Utc;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::database::repositories::recording_extras::{CalendarEventLink, RecordingExtras, RecordingExtrasRepository};

/// One transcript line as it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedLine {
    pub text: String,
    /// Wall-clock "HH:MM:SS" the line was heard.
    pub timestamp: String,
    /// Seconds from the start of the recording.
    pub audio_start_time: f64,
    pub audio_end_time: f64,
    pub duration: f64,
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

pub struct SavedTake {
    pub title: String,
    pub folder_path: Option<String>,
    pub platform: Option<String>,
    /// RFC3339.
    pub started_at: String,
    pub ended_at: String,
    pub lines: Vec<SavedLine>,
    pub extras: RecordingExtras,
    pub calendar_event: Option<CalendarEventLink>,
    /// Why live transcription stopped early, if it did (`meetings.transcription_error`).
    pub transcription_error: Option<String>,
}

/// Creates the meeting and returns its id.
pub async fn save_take(pool: &SqlitePool, take: SavedTake) -> Result<String, String> {
    let meeting_id = format!("meeting-{}", Uuid::new_v4());
    let now = Utc::now();
    // The transaction owns its connection, so it is back in the pool before the extras are written
    // (a pool of one, as in the tests, would otherwise wait on itself).
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;

    sqlx::query(
        "INSERT INTO meetings (id, title, created_at, updated_at, folder_path, platform, started_at, ended_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&meeting_id)
    .bind(&take.title)
    .bind(now)
    .bind(now)
    .bind(&take.folder_path)
    .bind(&take.platform)
    .bind(&take.started_at)
    .bind(&take.ended_at)
    .execute(&mut *tx)
    .await
    .map_err(|e| format!("Failed to save the recording: {e}"))?;

    for line in &take.lines {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(format!("transcript-{}", Uuid::new_v4()))
        .bind(&meeting_id)
        .bind(&line.text)
        .bind(&line.timestamp)
        .bind(line.audio_start_time)
        .bind(line.audio_end_time)
        .bind(line.duration)
        .bind(line.confidence)
        .bind(&line.uncertain_word)
        .bind(line.uncertain_start)
        .bind(line.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| format!("Failed to save the transcript: {e}"))?;
    }
    if let Some(reason) = &take.transcription_error {
        sqlx::query("UPDATE meetings SET transcription_error = ? WHERE id = ?")
            .bind(reason)
            .bind(&meeting_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())?;

    // Beside the audio and the words: best effort, never lose the take over them.
    if let Err(e) = RecordingExtrasRepository::save(pool, &meeting_id, &take.extras).await {
        log::warn!("Could not save markers and notes for {meeting_id}: {e}");
    }
    if let Some(link) = &take.calendar_event {
        if let Err(e) = link.store(pool, &meeting_id).await {
            log::warn!("Could not link {meeting_id} to its calendar event: {e}");
        }
    }
    Ok(meeting_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::recording_extras::{ConsentRecord, Marker, TypedNote};
    use crate::test_support::test_pool;

    fn line(text: &str, start: f64, end: f64) -> SavedLine {
        SavedLine {
            text: text.into(),
            timestamp: "10:00:00".into(),
            audio_start_time: start,
            audio_end_time: end,
            duration: end - start,
            confidence: Some(0.9),
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        }
    }

    fn take() -> SavedTake {
        SavedTake {
            title: "Meeting - Oct 1, 10:00".into(),
            folder_path: Some("/tmp/x".into()),
            platform: None,
            started_at: "2026-10-01T10:00:00Z".into(),
            ended_at: "2026-10-01T10:05:00Z".into(),
            lines: vec![line("Hello", 1.0, 2.5), line("World", 3.0, 4.0)],
            extras: RecordingExtras {
                consent: Some(ConsentRecord { announced_at: "2026-10-01T10:00:00Z".into(), ..Default::default() }),
                markers: vec![Marker { t: 3.0 }],
                notes: vec![TypedNote { t: 2.0, text: "price".into() }],
                ..Default::default()
            },
            calendar_event: CalendarEventLink::parse("evt-1", "apple"),
            transcription_error: None,
        }
    }

    #[tokio::test]
    async fn a_take_becomes_a_meeting_with_its_lines_and_extras() {
        let pool = test_pool().await;
        let id = save_take(&pool, take()).await.unwrap();
        let (title, lines): (String, i64) = sqlx::query_as(
            "SELECT m.title, (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = m.id) FROM meetings m WHERE m.id = ?",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!((title.as_str(), lines), ("Meeting - Oct 1, 10:00", 2));
        let extras = RecordingExtrasRepository::load(&pool, &id).await.unwrap();
        assert_eq!(extras.markers.len(), 1);
        assert_eq!(extras.notes.len(), 1);
        assert!(extras.consent.is_some());
        assert_eq!(CalendarEventLink::load(&pool, &id).await.unwrap().map(|l| l.id), Some("evt-1".to_string()));
    }

    #[tokio::test]
    async fn a_failure_reason_makes_the_session_partial_on_the_processing_screen() {
        let pool = test_pool().await;
        let mut t = take();
        t.transcription_error = Some("The transcriber stopped with an error: boom".into());
        let id = save_take(&pool, t).await.unwrap();
        let stored: (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = ?")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored.0.as_deref(), Some("The transcriber stopped with an error: boom"));
    }
}
