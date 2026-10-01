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

    /// SQL for "a voice nobody has named": the "Speaker N" placeholder Skjald gives a new voice. The
    /// owner's own voice is never one.
    const UNNAMED: &'static str =
        "display_name GLOB 'Speaker [0-9]*' AND display_name NOT GLOB 'Speaker [0-9]*[^0-9]*' AND id != 'speaker-me'";

    /// Keeps voice data to voices a person has named. For a voice still called "Speaker N":
    /// its averaged voice print is cleared (an unnamed voice is never matched in later meetings), and
    /// its stored samples are deleted once they are older than `max_age` or their meeting is gone
    /// (`meeting_id` goes NULL when a meeting is deleted). A sample is kept for a while so that naming
    /// the voice can still activate it after the meeting's audio has been deleted.
    /// Returns (voice prints cleared, samples deleted).
    pub async fn purge_unnamed(pool: &SqlitePool, max_age: chrono::Duration) -> Result<(u64, u64), SqlxError> {
        let cutoff = Utc::now() - max_age;
        let cleared = sqlx::query(&format!(
            "UPDATE speakers SET voiceprint = NULL, embedding_model = NULL
              WHERE voiceprint IS NOT NULL AND {}",
            Self::UNNAMED
        ))
        .execute(pool)
        .await?
        .rows_affected();
        let deleted = sqlx::query(&format!(
            "DELETE FROM speaker_embeddings
              WHERE speaker_id IN (SELECT id FROM speakers WHERE {})
                AND (meeting_id IS NULL OR created_at < ?)",
            Self::UNNAMED
        ))
        .bind(cutoff)
        .execute(pool)
        .await?
        .rows_affected();
        Ok((cleared, deleted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn speaker(pool: &SqlitePool, id: &str, name: &str, print: bool) {
        let sql = if print {
            "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at) VALUES (?, ?, x'0102', 'm', 'now', 'now')"
        } else {
            "INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES (?, ?, 'now', 'now')"
        };
        sqlx::query(sql).bind(id).bind(name).execute(pool).await.unwrap();
    }

    async fn meeting(pool: &SqlitePool, id: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 'M', 'now', 'now')")
            .bind(id)
            .execute(pool)
            .await
            .unwrap();
    }

    async fn sample(pool: &SqlitePool, id: &str, speaker_id: &str, meeting_id: Option<&str>, age_days: i64) {
        let at = Utc::now() - chrono::Duration::days(age_days);
        sqlx::query("INSERT INTO speaker_embeddings (id, speaker_id, meeting_id, embedding, embedding_model, created_at) VALUES (?, ?, ?, x'01', 'm', ?)")
            .bind(id)
            .bind(speaker_id)
            .bind(meeting_id)
            .bind(at)
            .execute(pool)
            .await
            .unwrap();
    }

    async fn count(pool: &SqlitePool, sql: &str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
    }

    #[tokio::test]
    async fn clears_the_print_of_an_unnamed_voice_but_never_a_named_one() {
        let pool = test_pool().await;
        speaker(&pool, "sp-unnamed", "Speaker 3", true).await;
        speaker(&pool, "sp-named", "Mette", true).await;
        speaker(&pool, "sp-ten", "Speaker 12", true).await;
        // A name that merely starts with "Speaker 3" is a name somebody chose.
        speaker(&pool, "sp-chosen", "Speaker 3 Andersen", true).await;

        let (cleared, _) = SpeakerEmbeddingsRepository::purge_unnamed(&pool, chrono::Duration::days(30)).await.unwrap();
        assert_eq!(cleared, 2);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL AND id IN ('sp-named', 'sp-chosen')").await, 2);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speakers WHERE voiceprint IS NOT NULL AND id IN ('sp-unnamed', 'sp-ten')").await, 0);
    }

    #[tokio::test]
    async fn keeps_a_recent_sample_of_an_unnamed_voice_so_naming_can_still_activate_it() {
        let pool = test_pool().await;
        speaker(&pool, "sp-1", "Speaker 1", false).await;
        meeting(&pool, "m1").await;
        meeting(&pool, "m2").await;
        sample(&pool, "recent", "sp-1", Some("m1"), 2).await;
        sample(&pool, "old", "sp-1", Some("m2"), 40).await;

        let (_, deleted) = SpeakerEmbeddingsRepository::purge_unnamed(&pool, chrono::Duration::days(30)).await.unwrap();
        assert_eq!(deleted, 1);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings WHERE id = 'recent'").await, 1);
    }

    #[tokio::test]
    async fn deletes_a_sample_whose_meeting_is_gone_and_leaves_named_voices_alone() {
        let pool = test_pool().await;
        speaker(&pool, "sp-1", "Speaker 1", false).await;
        speaker(&pool, "sp-named", "Mette", true).await;
        meeting(&pool, "m1").await;
        sample(&pool, "orphan", "sp-1", None, 0).await;
        sample(&pool, "named-old", "sp-named", Some("m1"), 400).await;
        sample(&pool, "named-orphan", "sp-named", None, 400).await;

        SpeakerEmbeddingsRepository::purge_unnamed(&pool, chrono::Duration::days(30)).await.unwrap();
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings WHERE id = 'orphan'").await, 0);
        assert_eq!(count(&pool, "SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = 'sp-named'").await, 2);
    }
}
