use crate::api::{TranscriptSearchResult, TranscriptSegment};
use chrono::Utc;
use sqlx::{Connection, Error as SqlxError, Row, SqlitePool};
use tracing::{error, info};
use uuid::Uuid;

pub struct TranscriptsRepository;

impl TranscriptsRepository {
    /// Saves a new meeting and its associated transcript segments.
    /// This function uses a transaction to ensure that either both the meeting
    /// and all its transcripts are saved, or none of them are.
    pub async fn save_transcript(
        pool: &SqlitePool,
        meeting_title: &str,
        transcripts: &[TranscriptSegment],
        folder_path: Option<String>,
        platform: Option<String>,
        started_at: Option<String>,
        ended_at: Option<String>,
        expected_speaker_count: Option<i64>,
    ) -> Result<String, SqlxError> {
        let meeting_id = format!("meeting-{}", Uuid::new_v4());

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        let now = Utc::now();

        // 1. Create the new meeting
        let result = sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, expected_speaker_count) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&meeting_id)
        .bind(meeting_title)
        .bind(now)
        .bind(now)
        .bind(&folder_path)
        .bind(&platform)
        .bind(&started_at)
        .bind(&ended_at)
        .bind(expected_speaker_count)
        .execute(&mut *transaction)
        .await;

        if let Err(e) = result {
            error!("Failed to create meeting '{}': {}", meeting_title, e);
            transaction.rollback().await?;
            return Err(e);
        }

        info!("Successfully created meeting with id: {}", meeting_id);

        // 2. Save each transcript segment with audio timing fields
        for segment in transcripts {
            let transcript_id = format!("transcript-{}", Uuid::new_v4());
            let result = sqlx::query(
                "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                          confidence, uncertain_word, uncertain_start, uncertain_end)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
            )
            .bind(&transcript_id)
            .bind(&meeting_id)
            .bind(&segment.text)
            .bind(&segment.timestamp)
            .bind(segment.audio_start_time)
            .bind(segment.audio_end_time)
            .bind(segment.duration)
            .bind(segment.confidence)
            .bind(&segment.uncertain_word)
            .bind(segment.uncertain_start)
            .bind(segment.uncertain_end)
            .execute(&mut *transaction)
            .await;

            if let Err(e) = result {
                error!(
                    "Failed to save transcript segment for meeting {}: {}",
                    meeting_id, e
                );
                transaction.rollback().await?;
                return Err(e);
            }
        }

        info!(
            "Successfully saved {} transcript segments for meeting {}",
            transcripts.len(),
            meeting_id
        );

        // Commit the transaction
        transaction.commit().await?;

        Ok(meeting_id)
    }

    /// Updates the text of existing transcript segments (e.g. user edits made in the
    /// transcript editor). Runs all updates in a single transaction so a partial
    /// failure doesn't leave some segments edited and others not. Returns the
    /// distinct meeting_ids touched, so callers can e.g. regenerate a per-meeting
    /// markdown export without a separate lookup.
    pub async fn update_transcript_texts(
        pool: &SqlitePool,
        updates: &[(String, String)],
    ) -> Result<Vec<String>, SqlxError> {
        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        let mut meeting_ids: Vec<String> = Vec::new();

        for (id, text) in updates {
            let result = sqlx::query(
                "UPDATE transcripts SET transcript = ? WHERE id = ? RETURNING meeting_id",
            )
            .bind(text)
            .bind(id)
            .fetch_optional(&mut *transaction)
            .await;

            match result {
                Ok(Some(row)) => {
                    let meeting_id: String = row.get("meeting_id");
                    if !meeting_ids.contains(&meeting_id) {
                        meeting_ids.push(meeting_id);
                    }
                }
                Ok(None) => {
                    error!("No transcript segment found with id {}", id);
                    transaction.rollback().await?;
                    return Err(SqlxError::Protocol(format!(
                        "No transcript segment found with id {}",
                        id
                    )));
                }
                Err(e) => {
                    error!("Failed to update transcript segment {}: {}", id, e);
                    transaction.rollback().await?;
                    return Err(e);
                }
            }
        }

        transaction.commit().await?;

        info!("Successfully updated {} transcript segments", updates.len());

        Ok(meeting_ids)
    }

    /// Searches for a query string within the transcripts.
    /// It returns a list of matching transcripts with context.
    pub async fn search_transcripts(
        pool: &SqlitePool,
        query: &str,
    ) -> Result<Vec<TranscriptSearchResult>, SqlxError> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }

        let search_query = format!("%{}%", query.to_lowercase());

        let rows = sqlx::query_as::<_, (String, String, String, String)>(
            "SELECT m.id, m.title, t.transcript, t.timestamp
             FROM meetings m
             JOIN transcripts t ON m.id = t.meeting_id
             WHERE LOWER(t.transcript) LIKE ?",
        )
        .bind(&search_query)
        .fetch_all(pool)
        .await?;

        let results = rows
            .into_iter()
            .map(|(id, title, transcript, timestamp)| {
                let match_context = Self::get_match_context(&transcript, query);
                TranscriptSearchResult {
                    id,
                    title,
                    match_context,
                    timestamp,
                }
            })
            .collect();

        Ok(results)
    }

    /// Helper function to extract a snippet of text around the first match of a query.
    fn get_match_context(transcript: &str, query: &str) -> String {
        let transcript_lower = transcript.to_lowercase();
        let query_lower = query.to_lowercase();

        match transcript_lower.find(&query_lower) {
            Some(match_index) => {
                let start_index = match_index.saturating_sub(100);
                let end_index = (match_index + query.len() + 100).min(transcript.len());

                let mut context = String::new();
                if start_index > 0 {
                    context.push_str("...");
                }
                context.push_str(&transcript[start_index..end_index]);
                if end_index < transcript.len() {
                    context.push_str("...");
                }
                context
            }
            None => transcript.chars().take(200).collect(), // Fallback to the start of the transcript
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::TranscriptSegment;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn update_transcript_texts_returns_distinct_touched_meeting_ids() {
        let pool = test_pool().await;

        let segments = vec![
            TranscriptSegment {
                id: "seg-1".to_string(),
                text: "hello".to_string(),
                timestamp: "00:00".to_string(),
                audio_start_time: Some(0.0),
                audio_end_time: Some(1.0),
                duration: Some(1.0),
                confidence: None,
                uncertain_word: None,
                uncertain_start: None,
                uncertain_end: None,
            },
            TranscriptSegment {
                id: "seg-2".to_string(),
                text: "world".to_string(),
                timestamp: "00:01".to_string(),
                audio_start_time: Some(1.0),
                audio_end_time: Some(2.0),
                duration: Some(1.0),
                confidence: None,
                uncertain_word: None,
                uncertain_start: None,
                uncertain_end: None,
            },
        ];
        let meeting_id = TranscriptsRepository::save_transcript(
            &pool,
            "Test Meeting",
            &segments,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        // save_transcript assigns its own row ids (not segment.id), so look up what
        // was actually persisted before editing it.
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time ASC",
        )
        .bind(&meeting_id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(ids.len(), 2);

        let updates = vec![
            (ids[0].clone(), "hello edited".to_string()),
            (ids[1].clone(), "world edited".to_string()),
        ];
        let touched = TranscriptsRepository::update_transcript_texts(&pool, &updates)
            .await
            .unwrap();

        assert_eq!(touched, vec![meeting_id]);

        let texts: Vec<String> =
            sqlx::query_scalar("SELECT transcript FROM transcripts ORDER BY audio_start_time ASC")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(texts, vec!["hello edited", "world edited"]);
    }

    #[tokio::test]
    async fn a_live_save_stores_confidence_and_leaves_missing_confidence_null() {
        let pool = test_pool().await;
        let segment = |text: &str, start: f64, confidence: Option<f32>, word: Option<&str>| TranscriptSegment {
            id: "x".to_string(),
            text: text.to_string(),
            timestamp: "00:00".to_string(),
            audio_start_time: Some(start),
            audio_end_time: Some(start + 1.0),
            duration: Some(1.0),
            confidence,
            uncertain_word: word.map(str::to_string),
            uncertain_start: word.map(|_| 4),
            uncertain_end: word.map(|_| 12),
        };
        let segments = vec![
            segment("met Bergmann", 0.0, Some(0.41), Some("Bergmann")),
            segment("all good", 1.0, None, None),
        ];
        let meeting_id = TranscriptsRepository::save_transcript(&pool, "T", &segments, None, None, None, None, None)
            .await
            .unwrap();

        let rows: Vec<(String, Option<f64>, Option<String>, Option<i64>)> = sqlx::query_as(
            "SELECT transcript, confidence, uncertain_word, uncertain_start FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time",
        )
        .bind(&meeting_id)
        .fetch_all(&pool)
        .await
        .unwrap();
        assert!((rows[0].1.unwrap() - 0.41).abs() < 1e-6);
        assert_eq!((rows[0].2.as_deref(), rows[0].3), (Some("Bergmann"), Some(4)));
        assert_eq!(rows[1].1, None);
        assert_eq!(rows[1].2, None);
    }

    #[tokio::test]
    async fn update_transcript_texts_rolls_back_on_missing_id() {
        let pool = test_pool().await;

        let segments = vec![TranscriptSegment {
            id: "seg-1".to_string(),
            text: "hello".to_string(),
            timestamp: "00:00".to_string(),
            audio_start_time: Some(0.0),
            audio_end_time: Some(1.0),
            duration: Some(1.0),
            confidence: None,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        }];
        let meeting_id = TranscriptsRepository::save_transcript(
            &pool,
            "Test Meeting",
            &segments,
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();
        let id: String = sqlx::query_scalar("SELECT id FROM transcripts WHERE meeting_id = ?")
            .bind(&meeting_id)
            .fetch_one(&pool)
            .await
            .unwrap();

        let updates = vec![
            (id.clone(), "hello edited".to_string()),
            ("does-not-exist".to_string(), "irrelevant".to_string()),
        ];
        let result = TranscriptsRepository::update_transcript_texts(&pool, &updates).await;
        assert!(result.is_err());

        let text: String = sqlx::query_scalar("SELECT transcript FROM transcripts WHERE id = ?")
            .bind(&id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(text, "hello", "partial update must be rolled back");
    }
}
