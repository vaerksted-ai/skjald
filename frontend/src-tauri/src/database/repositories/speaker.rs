use crate::database::models::Speaker;
use chrono::Utc;
use sqlx::{Connection, Error as SqlxError, SqlitePool};
use tracing::error;

pub struct SpeakersRepository;

impl SpeakersRepository {
    pub async fn create_speaker(
        pool: &SqlitePool,
        id: &str,
        display_name: &str,
    ) -> Result<(), SqlxError> {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at)
             VALUES (?, ?, NULL, NULL, ?, ?)",
        )
        .bind(id)
        .bind(display_name)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn get_speakers_by_ids(
        pool: &SqlitePool,
        ids: &[String],
    ) -> Result<Vec<Speaker>, SqlxError> {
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

    pub async fn rename_speaker(
        pool: &SqlitePool,
        speaker_id: &str,
        new_name: &str,
    ) -> Result<bool, SqlxError> {
        let now = Utc::now();
        let rows_affected =
            sqlx::query("UPDATE speakers SET display_name = ?, updated_at = ? WHERE id = ?")
                .bind(new_name)
                .bind(now)
                .bind(speaker_id)
                .execute(pool)
                .await?
                .rows_affected();

        Ok(rows_affected > 0)
    }

    /// Assigns each `(transcript_id, speaker_id)` pair in one transaction, so a
    /// diarization run either labels every transcript row or none of them.
    pub async fn assign_transcript_speakers(
        pool: &SqlitePool,
        assignments: &[(String, String)],
    ) -> Result<u64, SqlxError> {
        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        let mut total_affected = 0u64;
        for (transcript_id, speaker_id) in assignments {
            let result = sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = ?")
                .bind(speaker_id)
                .bind(transcript_id)
                .execute(&mut *transaction)
                .await;

            match result {
                Ok(res) => total_affected += res.rows_affected(),
                Err(e) => {
                    error!(
                        "Failed to assign speaker {} to transcript {}: {}",
                        speaker_id, transcript_id, e
                    );
                    transaction.rollback().await?;
                    return Err(e);
                }
            }
        }

        transaction.commit().await?;

        Ok(total_affected)
    }
}
