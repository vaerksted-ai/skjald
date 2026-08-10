use super::speaker_embeddings::SpeakerEmbeddingsRepository;
use crate::database::models::Speaker;
use chrono::Utc;
use sqlx::{Connection, Error as SqlxError, SqlitePool};
use tracing::error;

/// Fixed pseudo-speaker id for the local user's own voice in an online-meeting
/// recording (Phase 3 mic/system diarization split). Seeded via `INSERT OR IGNORE`
/// in the `meetings.platform` migration and never given a voiceprint, so it can
/// never be matched as "a colleague" in someone else's meeting.
pub const ME_SPEAKER_ID: &str = "speaker-me";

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

    /// Assigns each `(transcript_id, speaker_id)` pair and sets
    /// `meetings.diarization_status = 'completed'` in one transaction, so
    /// "transcripts have a speaker_id" and "meeting says diarization completed"
    /// can never disagree -- either the whole run lands, or none of it does.
    pub async fn assign_transcript_speakers(
        pool: &SqlitePool,
        meeting_id: &str,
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

        if let Err(e) = sqlx::query("UPDATE meetings SET diarization_status = 'completed' WHERE id = ?")
            .bind(meeting_id)
            .execute(&mut *transaction)
            .await
        {
            error!(
                "Failed to set diarization_status = completed for meeting {}: {}",
                meeting_id, e
            );
            transaction.rollback().await?;
            return Err(e);
        }

        transaction.commit().await?;

        Ok(total_affected)
    }

    /// Speakers actually used in one meeting -- the safe match pool for reassigning
    /// a single segment by typed name. Speakers are global (see module docs on the
    /// table), so matching against *all* speakers here would risk silently merging
    /// identities across unrelated meetings just because two people share a name.
    pub async fn get_speakers_for_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<Speaker>, SqlxError> {
        sqlx::query_as::<_, Speaker>(
            "SELECT DISTINCT s.* FROM speakers s
             INNER JOIN transcripts t ON t.speaker_id = s.id
             WHERE t.meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    /// Reassigns a single transcript segment to a different speaker_id, without
    /// touching any other segment. Unlike `assign_transcript_speakers`, this is a
    /// one-off manual correction, not a diarization run, so it doesn't touch
    /// `meetings.diarization_status`.
    pub async fn reassign_transcript_speaker(
        pool: &SqlitePool,
        transcript_id: &str,
        speaker_id: &str,
    ) -> Result<bool, SqlxError> {
        let rows_affected = sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = ?")
            .bind(speaker_id)
            .bind(transcript_id)
            .execute(pool)
            .await?
            .rows_affected();

        Ok(rows_affected > 0)
    }

    /// Reassigns every segment in one meeting from one speaker to another --
    /// used to merge two speakers that turn out to be the same person, rather
    /// than ending up with two same-named speakers in the meeting.
    pub async fn reassign_all_meeting_transcripts(
        pool: &SqlitePool,
        meeting_id: &str,
        from_speaker_id: &str,
        to_speaker_id: &str,
    ) -> Result<u64, SqlxError> {
        let rows_affected = sqlx::query(
            "UPDATE transcripts SET speaker_id = ? WHERE meeting_id = ? AND speaker_id = ?",
        )
        .bind(to_speaker_id)
        .bind(meeting_id)
        .bind(from_speaker_id)
        .execute(pool)
        .await?
        .rows_affected();

        Ok(rows_affected)
    }

    /// Speakers with a cached voiceprint centroid -- the candidate pool for
    /// cross-meeting voice matching. Excludes the fixed "Me" pseudo-speaker even
    /// though it's never expected to have a voiceprint -- belt-and-suspenders so
    /// the local user's own voice can never surface as "a matched colleague".
    pub async fn get_enrolled_speakers(pool: &SqlitePool) -> Result<Vec<Speaker>, SqlxError> {
        sqlx::query_as::<_, Speaker>(
            "SELECT * FROM speakers WHERE voiceprint IS NOT NULL AND id != ?",
        )
        .bind(ME_SPEAKER_ID)
        .fetch_all(pool)
        .await
    }

    pub async fn update_voiceprint(
        pool: &SqlitePool,
        speaker_id: &str,
        voiceprint: &[u8],
        embedding_model: &str,
    ) -> Result<bool, SqlxError> {
        let now = Utc::now();
        let rows_affected = sqlx::query(
            "UPDATE speakers SET voiceprint = ?, embedding_model = ?, updated_at = ? WHERE id = ?",
        )
        .bind(voiceprint)
        .bind(embedding_model)
        .bind(now)
        .bind(speaker_id)
        .execute(pool)
        .await?
        .rows_affected();

        Ok(rows_affected > 0)
    }

    /// Recomputes `voiceprint` as the mean of every `speaker_embeddings` sample
    /// for this speaker, so a growing sample set stays a true average rather
    /// than a blindly-blended running mean. No-op if no samples exist yet.
    pub async fn recompute_centroid(pool: &SqlitePool, speaker_id: &str) -> Result<(), SqlxError> {
        let samples = SpeakerEmbeddingsRepository::get_samples_for_speaker(pool, speaker_id).await?;
        let Some((_, embedding_model)) = samples.first() else {
            return Ok(());
        };
        let embedding_model = embedding_model.clone();

        let dim = samples[0].0.len() / std::mem::size_of::<f32>();
        let mut sum = vec![0f32; dim];
        for (blob, _) in &samples {
            let values: Vec<f32> = bytemuck::pod_collect_to_vec(blob);
            for (acc, v) in sum.iter_mut().zip(values.iter()) {
                *acc += v;
            }
        }
        let count = samples.len() as f32;
        for v in sum.iter_mut() {
            *v /= count;
        }

        let centroid_blob = bytemuck::cast_slice(&sum).to_vec();
        Self::update_voiceprint(pool, speaker_id, &centroid_blob, &embedding_model).await?;

        Ok(())
    }
}
