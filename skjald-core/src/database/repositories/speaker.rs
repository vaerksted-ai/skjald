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
        let mut tx = pool.begin().await?;
        let rows_affected =
            sqlx::query("UPDATE speakers SET display_name = ?, updated_at = ? WHERE id = ?")
                .bind(new_name)
                .bind(now)
                .bind(speaker_id)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        // Dormant: nothing is recorded unless sync is on (the name travels inside the lines).
        crate::sync::journal::record_speaker_renamed(&mut tx, speaker_id).await?;
        tx.commit().await?;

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

    /// Atomically finds-or-creates a speaker by name within this meeting's speaker
    /// pool and reassigns one transcript segment to it. `BEGIN IMMEDIATE` claims
    /// SQLite's single write lock up front (rather than at the first write), so
    /// concurrent calls -- e.g. reassigning several segments to the same
    /// brand-new name in one batch -- serialize around the whole
    /// check-then-create sequence instead of racing past the "does this speaker
    /// already exist" check and each creating their own duplicate speaker.
    /// `new_speaker_id` is only used if no existing match is found.
    pub async fn find_or_create_speaker_and_reassign(
        pool: &SqlitePool,
        meeting_id: &str,
        transcript_id: &str,
        speaker_name: &str,
        new_speaker_id: &str,
    ) -> Result<(String, String), SqlxError> {
        let mut conn = pool.acquire().await?;
        sqlx::query("BEGIN IMMEDIATE").execute(&mut *conn).await?;

        let meeting_speakers = match sqlx::query_as::<_, Speaker>(
            "SELECT DISTINCT s.* FROM speakers s
             INNER JOIN transcripts t ON t.speaker_id = s.id
             WHERE t.meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_all(&mut *conn)
        .await
        {
            Ok(speakers) => speakers,
            Err(e) => {
                let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
                return Err(e);
            }
        };

        let existing = meeting_speakers.into_iter().find(|s| {
            s.id != ME_SPEAKER_ID && s.display_name.trim().eq_ignore_ascii_case(speaker_name)
        });

        let (speaker_id, display_name) = if let Some(speaker) = existing {
            (speaker.id, speaker.display_name)
        } else {
            let now = Utc::now();
            if let Err(e) = sqlx::query(
                "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at)
                 VALUES (?, ?, NULL, NULL, ?, ?)",
            )
            .bind(new_speaker_id)
            .bind(speaker_name)
            .bind(now)
            .bind(now)
            .execute(&mut *conn)
            .await
            {
                let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
                return Err(e);
            }
            (new_speaker_id.to_string(), speaker_name.to_string())
        };

        if let Err(e) = sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = ?")
            .bind(&speaker_id)
            .bind(transcript_id)
            .execute(&mut *conn)
            .await
        {
            let _ = sqlx::query("ROLLBACK").execute(&mut *conn).await;
            return Err(e);
        }

        sqlx::query("COMMIT").execute(&mut *conn).await?;

        Ok((speaker_id, display_name))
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

    /// Folds every other speaker named `name` that shares a meeting with
    /// `keep_id` into `keep_id`: transcripts, line corrections and voice samples
    /// move over and the emptied speaker is deleted. Naming two clusters of one
    /// recording the same name means "this is the same person". Speakers with
    /// the same name that never share a meeting are left alone (two real people
    /// can be called Anna). Returns the number of speakers merged away.
    pub async fn merge_same_named_in_shared_meetings(
        pool: &SqlitePool,
        keep_id: &str,
        name: &str,
    ) -> Result<usize, SqlxError> {
        let duplicates: Vec<(String,)> = sqlx::query_as(
            "SELECT DISTINCT s.id FROM speakers s
             INNER JOIN transcripts t ON t.speaker_id = s.id
             WHERE s.id != ? AND s.id != ? AND LOWER(TRIM(s.display_name)) = LOWER(TRIM(?))
               AND t.meeting_id IN (SELECT meeting_id FROM transcripts WHERE speaker_id = ?)",
        )
        .bind(keep_id)
        .bind(ME_SPEAKER_ID)
        .bind(name)
        .bind(keep_id)
        .fetch_all(pool)
        .await?;

        let mut merged = 0;
        for (dup_id,) in &duplicates {
            let mut tx = pool.begin().await?;
            sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE speaker_id = ?")
                .bind(keep_id)
                .bind(dup_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE transcript_edits SET speaker_id = ? WHERE speaker_id = ?")
                .bind(keep_id)
                .bind(dup_id)
                .execute(&mut *tx)
                .await?;
            // One sample per (speaker, meeting): keep the target's where both exist.
            sqlx::query("UPDATE OR IGNORE speaker_embeddings SET speaker_id = ? WHERE speaker_id = ?")
                .bind(keep_id)
                .bind(dup_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM speaker_embeddings WHERE speaker_id = ?")
                .bind(dup_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query("DELETE FROM speakers WHERE id = ?")
                .bind(dup_id)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            merged += 1;
        }

        if merged > 0 {
            Self::recompute_centroid(pool, keep_id).await?;
        }
        Ok(merged)
    }

    /// Speakers with a cached voiceprint centroid -- the candidate pool for
    /// cross-meeting voice matching. Includes the fixed "Me" speaker when the owner
    /// has taught Skjald their voice, so a voice that sounds like the owner is
    /// labelled "Me" where the microphone hears everyone. Callers that split the
    /// microphone from the other side's audio leave "Me" out for the other side.
    pub async fn get_enrolled_speakers(pool: &SqlitePool) -> Result<Vec<Speaker>, SqlxError> {
        sqlx::query_as::<_, Speaker>("SELECT * FROM speakers WHERE voiceprint IS NOT NULL")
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
