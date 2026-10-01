use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct SpeakerEmbeddingsRepository;

impl SpeakerEmbeddingsRepository {
    /// Idempotent per `(speaker_id, meeting_id)` via the table's unique index --
    /// re-enrolling or reinforcing the same speaker within the same meeting
    /// replaces the prior sample rather than accumulating duplicates.
    pub async fn upsert_sample(
        pool: &SqlitePool,
        id: &str,
        speaker_id: &str,
        meeting_id: &str,
        embedding: &[u8],
        embedding_model: &str,
    ) -> Result<(), SqlxError> {
        let now = Utc::now();
        sqlx::query(
            "INSERT OR REPLACE INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(speaker_id)
        .bind(meeting_id)
        .bind(embedding)
        .bind(embedding_model)
        .bind(now)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn get_samples_for_speaker(
        pool: &SqlitePool,
        speaker_id: &str,
    ) -> Result<Vec<(Vec<u8>, String)>, SqlxError> {
        sqlx::query_as::<_, (Vec<u8>, String)>(
            "SELECT embedding, embedding_model FROM speaker_embeddings WHERE speaker_id = ?",
        )
        .bind(speaker_id)
        .fetch_all(pool)
        .await
    }

    /// Whether a sample already exists for this exact `(speaker_id, meeting_id)` pair --
    /// lets `voiceprint::enroll_speaker` short-circuit when Phase 3's online-mode
    /// diarization pass already persisted one during its initial run, since by the
    /// time a user renames a speaker the transient system-audio file is long deleted.
    pub async fn sample_exists(
        pool: &SqlitePool,
        speaker_id: &str,
        meeting_id: &str,
    ) -> Result<bool, SqlxError> {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = ? AND meeting_id = ?",
        )
        .bind(speaker_id)
        .bind(meeting_id)
        .fetch_one(pool)
        .await?;
        Ok(count > 0)
    }
}
