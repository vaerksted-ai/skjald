use crate::database::models::{Transcript, TranscriptEdit};
use crate::sync::journal::{self, ObjectKind};
use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};
use std::collections::HashMap;

/// The correction overlay on a meeting's transcript. The original
/// `transcripts` row is never written to: reads apply the overlay, and
/// exports / payloads mark corrected lines `edited: true`.
pub struct TranscriptEditsRepository;

impl TranscriptEditsRepository {
    pub async fn list_for_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<TranscriptEdit>, SqlxError> {
        sqlx::query_as::<_, TranscriptEdit>(
            "SELECT * FROM transcript_edits WHERE meeting_id = ? ORDER BY created_at ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    /// Updates the correction for one line. Each part is independent:
    /// `None` leaves that part as it is; a value equal to the original (or an
    /// empty text) clears that part's correction; anything else sets it. When
    /// neither part is corrected any more the overlay row is removed.
    ///
    /// Returns the stored edit, or `None` when the line is back to its original.
    pub async fn set(
        pool: &SqlitePool,
        meeting_id: &str,
        line_id: &str,
        text: Option<&str>,
        speaker_id: Option<&str>,
    ) -> Result<Option<TranscriptEdit>, SqlxError> {
        let mut tx = pool.begin().await?;
        let original = sqlx::query_as::<_, Transcript>(
            "SELECT * FROM transcripts WHERE id = ? AND meeting_id = ?",
        )
        .bind(line_id)
        .bind(meeting_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SqlxError::RowNotFound)?;

        let existing = sqlx::query_as::<_, TranscriptEdit>(
            "SELECT * FROM transcript_edits WHERE meeting_id = ? AND line_id = ?",
        )
        .bind(meeting_id)
        .bind(line_id)
        .fetch_optional(&mut *tx)
        .await?;

        let next_text: Option<String> = match text.map(str::trim) {
            None => existing.as_ref().and_then(|e| e.text.clone()),
            Some(t) if t.is_empty() || t == original.transcript.trim() => None,
            Some(t) => Some(t.to_string()),
        };
        let next_speaker: Option<String> = match speaker_id {
            None => existing.as_ref().and_then(|e| e.speaker_id.clone()),
            Some(s) if original.speaker_id.as_deref() == Some(s) => None,
            Some(s) => Some(s.to_string()),
        };

        if next_text.is_none() && next_speaker.is_none() {
            sqlx::query("DELETE FROM transcript_edits WHERE meeting_id = ? AND line_id = ?")
                .bind(meeting_id)
                .bind(line_id)
                .execute(&mut *tx)
                .await?;
            // A reverted correction is removed (a tombstone once sync is on; nothing otherwise).
            if existing.is_some() {
                journal::record_delete(&mut tx, ObjectKind::Edits, &journal::ids::edits(meeting_id, line_id)).await?;
            }
            tx.commit().await?;
            return Ok(None);
        }

        sqlx::query(
            "INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(meeting_id, line_id) DO UPDATE SET
                text = excluded.text, speaker_id = excluded.speaker_id, created_at = excluded.created_at",
        )
        .bind(meeting_id)
        .bind(line_id)
        .bind(&next_text)
        .bind(&next_speaker)
        .bind(Utc::now())
        .execute(&mut *tx)
        .await?;
        journal::record_upsert(&mut tx, ObjectKind::Edits, &journal::ids::edits(meeting_id, line_id)).await?;

        let stored = sqlx::query_as::<_, TranscriptEdit>(
            "SELECT * FROM transcript_edits WHERE meeting_id = ? AND line_id = ?",
        )
        .bind(meeting_id)
        .bind(line_id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(stored)
    }
}

/// A transcript line with its correction applied.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ResolvedLine {
    pub id: String,
    pub t: Option<f64>,
    pub speaker_id: Option<String>,
    pub text: String,
    pub edited: bool,
}

/// Applies the overlay to `lines` (in their given order).
pub fn apply_edits(lines: &[Transcript], edits: &[TranscriptEdit]) -> Vec<ResolvedLine> {
    let by_line: HashMap<&str, &TranscriptEdit> =
        edits.iter().map(|e| (e.line_id.as_str(), e)).collect();
    lines
        .iter()
        .map(|line| {
            let edit = by_line.get(line.id.as_str());
            ResolvedLine {
                id: line.id.clone(),
                t: line.audio_start_time,
                speaker_id: edit
                    .and_then(|e| e.speaker_id.clone())
                    .or_else(|| line.speaker_id.clone()),
                text: edit
                    .and_then(|e| e.text.clone())
                    .unwrap_or_else(|| line.transcript.clone()),
                edited: edit.is_some(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn seed(pool: &SqlitePool) {
        let now = Utc::now();
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(pool)
            .await
            .unwrap();
        for (id, text, speaker, at) in [("l1", "Vi skærer.", "s1", 1.0), ("l2", "Lock the scope.", "s2", 4.0)] {
            sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, ?, ?)")
                .bind(speaker)
                .bind(speaker)
                .bind(now)
                .bind(now)
                .execute(pool)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id)
                 VALUES (?, 'm1', ?, '00:00', ?, ?)",
            )
            .bind(id)
            .bind(text)
            .bind(at)
            .bind(speaker)
            .execute(pool)
            .await
            .unwrap();
        }
    }

    async fn original_text(pool: &SqlitePool, id: &str) -> String {
        sqlx::query_as::<_, (String,)>("SELECT transcript FROM transcripts WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
            .0
    }

    #[tokio::test]
    async fn edit_is_an_overlay_and_never_touches_the_original() {
        let pool = test_pool().await;
        seed(&pool).await;

        let edit = TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Vi skærer ned."), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(edit.text.as_deref(), Some("Vi skærer ned."));
        assert_eq!(original_text(&pool, "l1").await, "Vi skærer.");

        let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(&pool, "m1")
            .await
            .unwrap();
        let edits = TranscriptEditsRepository::list_for_meeting(&pool, "m1").await.unwrap();
        let resolved = apply_edits(&lines, &edits);
        let l1 = resolved.iter().find(|l| l.id == "l1").unwrap();
        let l2 = resolved.iter().find(|l| l.id == "l2").unwrap();
        assert_eq!((l1.text.as_str(), l1.edited), ("Vi skærer ned.", true));
        assert_eq!((l2.text.as_str(), l2.edited), ("Lock the scope.", false));
    }

    #[tokio::test]
    async fn single_line_speaker_override() {
        let pool = test_pool().await;
        seed(&pool).await;
        TranscriptEditsRepository::set(&pool, "m1", "l1", None, Some("s2")).await.unwrap();
        let lines = crate::database::repositories::meeting::MeetingsRepository::get_all_meeting_transcripts(&pool, "m1")
            .await
            .unwrap();
        let edits = TranscriptEditsRepository::list_for_meeting(&pool, "m1").await.unwrap();
        let l1 = apply_edits(&lines, &edits).into_iter().find(|l| l.id == "l1").unwrap();
        assert_eq!(l1.speaker_id.as_deref(), Some("s2"));
    }

    #[tokio::test]
    async fn correcting_one_part_keeps_the_other() {
        let pool = test_pool().await;
        seed(&pool).await;
        TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Vi skærer ned."), None).await.unwrap();
        let both = TranscriptEditsRepository::set(&pool, "m1", "l1", None, Some("s2"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(both.text.as_deref(), Some("Vi skærer ned."));
        assert_eq!(both.speaker_id.as_deref(), Some("s2"));

        // Reverting the text leaves the speaker correction in place.
        let speaker_only = TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Vi skærer."), None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(speaker_only.text, None);
        assert_eq!(speaker_only.speaker_id.as_deref(), Some("s2"));
    }

    #[tokio::test]
    async fn reverting_to_the_original_removes_the_overlay() {
        let pool = test_pool().await;
        seed(&pool).await;
        TranscriptEditsRepository::set(&pool, "m1", "l1", Some("Changed."), None).await.unwrap();
        let back = TranscriptEditsRepository::set(&pool, "m1", "l1", Some(" Vi skærer. "), Some("s1"))
            .await
            .unwrap();
        assert!(back.is_none());
        assert!(TranscriptEditsRepository::list_for_meeting(&pool, "m1").await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_line_from_another_meeting_is_refused() {
        let pool = test_pool().await;
        seed(&pool).await;
        let err = TranscriptEditsRepository::set(&pool, "other", "l1", Some("x"), None).await;
        assert!(matches!(err, Err(SqlxError::RowNotFound)));
    }
}
