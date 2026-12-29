use crate::sessions::{MeetingDetails, MeetingTranscript};
use crate::database::models::{MeetingModel, Transcript};
use crate::database::repositories::speaker::SpeakersRepository;
use crate::sync::journal::{self, ObjectKind};
use chrono::Utc;
use sqlx::{Connection, Error as SqlxError, SqliteConnection, SqlitePool};
use tracing::{error, info};

pub struct MeetingsRepository;

impl MeetingsRepository {
    pub async fn get_meetings(pool: &SqlitePool) -> Result<Vec<MeetingModel>, sqlx::Error> {
        let meetings =
            sqlx::query_as::<_, MeetingModel>("SELECT * FROM meetings ORDER BY created_at DESC")
                .fetch_all(pool)
                .await?;
        Ok(meetings)
    }

    pub async fn delete_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<bool, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        match delete_meeting_with_transaction(&mut transaction, meeting_id).await {
            Ok(success) => {
                if success {
                    transaction.commit().await?;
                    info!(
                        "Successfully deleted meeting {} and all associated data",
                        meeting_id
                    );
                    // Voices nobody named keep no sample once their meeting is gone. Waiting for the
                    // next diarization to notice would leave the embedding on disk indefinitely.
                    if let Err(e) = crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository::purge_unnamed(
                        pool,
                        chrono::Duration::days(crate::engines::diarization::UNNAMED_SAMPLE_DAYS),
                    )
                    .await
                    {
                        error!("Failed to purge unnamed voice samples after deleting {}: {}", meeting_id, e);
                    }
                    Ok(true)
                } else {
                    transaction.rollback().await?;
                    Ok(false)
                }
            }
            Err(e) => {
                let _ = transaction.rollback().await;
                error!("Failed to delete meeting {}: {}", meeting_id, e);
                Err(e)
            }
        }
    }

    pub async fn get_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<MeetingDetails>, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        // Get meeting details
        let meeting: Option<MeetingModel> =
            sqlx::query_as("SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, tag, expected_speaker_count FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(&mut *transaction)
                .await?;

        if meeting.is_none() {
            transaction.rollback().await?;
            return Err(SqlxError::RowNotFound);
        }

        if let Some(meeting) = meeting {
            // Get all transcripts for this meeting
            let transcripts =
                sqlx::query_as::<_, Transcript>("SELECT * FROM transcripts WHERE meeting_id = ?")
                    .bind(meeting_id)
                    .fetch_all(&mut *transaction)
                    .await?;

            transaction.commit().await?;

            // Look up speaker display names for any diarized rows before converting.
            let speaker_ids: Vec<String> = transcripts
                .iter()
                .filter_map(|t| t.speaker_id.clone())
                .collect::<std::collections::HashSet<_>>()
                .into_iter()
                .collect();
            let speaker_names: std::collections::HashMap<String, String> =
                match SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids).await {
                    Ok(speakers) => speakers
                        .into_iter()
                        .map(|s| (s.id, s.display_name))
                        .collect(),
                    Err(e) => {
                        error!("Failed to fetch speakers for meeting {}: {}", meeting_id, e);
                        std::collections::HashMap::new()
                    }
                };

            // Convert Transcript to MeetingTranscript
            let meeting_transcripts = transcripts
                .into_iter()
                .map(|t| {
                    let speaker_name = t
                        .speaker_id
                        .as_ref()
                        .and_then(|id| speaker_names.get(id).cloned());
                    MeetingTranscript {
                        id: t.id,
                        text: t.transcript,
                        timestamp: t.timestamp,
                        audio_start_time: t.audio_start_time,
                        audio_end_time: t.audio_end_time,
                        duration: t.duration,
                        speaker_id: t.speaker_id,
                        speaker_name,
                    }
                })
                .collect::<Vec<_>>();

            Ok(Some(MeetingDetails {
                id: meeting.id,
                title: meeting.title,
                created_at: meeting.created_at.0.to_rfc3339(),
                updated_at: meeting.updated_at.0.to_rfc3339(),
                transcripts: meeting_transcripts,
            }))
        } else {
            transaction.rollback().await?;
            Ok(None)
        }
    }

    /// Paginated meetings listing (`get_meetings` above has no pagination),
    /// used by the local API's `GET /api/v1/meetings` route.
    pub async fn get_meetings_paginated(
        pool: &SqlitePool,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<MeetingModel>, i64), SqlxError> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings")
            .fetch_one(pool)
            .await?;

        let meetings = sqlx::query_as::<_, MeetingModel>(
            "SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, tag, expected_speaker_count FROM meetings ORDER BY created_at DESC LIMIT ? OFFSET ?",
        )
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

        Ok((meetings, total.0))
    }

    /// Get meeting metadata without transcripts (for pagination)
    pub async fn get_meeting_metadata(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<MeetingModel>, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let meeting: Option<MeetingModel> =
            sqlx::query_as("SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, tag, expected_speaker_count FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(pool)
                .await?;

        Ok(meeting)
    }

    /// Sets `diarization_status` unconditionally (`pending`/`running`/`unavailable`
    /// transitions, and the startup sweep's `failed` reconciliation). The
    /// `completed` transition instead happens inside
    /// `SpeakersRepository::assign_transcript_speakers`'s own transaction, so it
    /// can never disagree with whether transcripts actually got a speaker_id.
    /// A 0-row-affected result (meeting deleted concurrently) is a silent no-op,
    /// not an error -- see the plan's "meeting deletion mid-diarization" note.
    pub async fn set_diarization_status(
        pool: &SqlitePool,
        meeting_id: &str,
        status: &str,
    ) -> Result<(), SqlxError> {
        sqlx::query("UPDATE meetings SET diarization_status = ? WHERE id = ?")
            .bind(status)
            .bind(meeting_id)
            .execute(pool)
            .await?;

        Ok(())
    }

    /// Atomically claims the right to dispatch this meeting's
    /// `transcription.completed` webhook. Diarization can reach a terminal
    /// state through three independent call sites -- the synchronous
    /// `unavailable`/guard-collision path in `api_save_transcript`,
    /// `run_diarization` finishing in the background, and the startup sweep
    /// reconciling a stale `running` row -- and any of them can fire for the
    /// same meeting after another already has. Returns `true` only for the
    /// caller that wins the race (the column was still `NULL`); every other
    /// caller gets `false` and must not dispatch.
    pub async fn try_claim_transcription_webhook_dispatch(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<bool, SqlxError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "UPDATE meetings SET transcription_webhook_dispatched_at = ? \
             WHERE id = ? AND transcription_webhook_dispatched_at IS NULL RETURNING id",
        )
        .bind(Utc::now().to_rfc3339())
        .bind(meeting_id)
        .fetch_all(pool)
        .await?;

        Ok(!rows.is_empty())
    }

    /// Claims the one outcome_ready notification a meeting ever gets. True
    /// for exactly one caller; false if it was already claimed (or the meeting
    /// is gone).
    pub async fn try_claim_outcome_notification(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<bool, SqlxError> {
        let result = sqlx::query(
            "UPDATE meetings SET outcome_notified_at = ? WHERE id = ? AND outcome_notified_at IS NULL",
        )
        .bind(Utc::now())
        .bind(meeting_id)
        .execute(pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Folders of the meetings whose speaker separation was cut off. Their temporary call audio is
    /// kept at launch so the resumed run can still split mic from call.
    pub async fn interrupted_diarization_folders(pool: &SqlitePool) -> Result<Vec<String>, SqlxError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT folder_path FROM meetings WHERE diarization_status = 'running' AND folder_path IS NOT NULL AND deleted_at IS NULL",
        )
        .fetch_all(pool)
        .await?;

        Ok(rows.into_iter().map(|(folder,)| folder).collect())
    }

    /// Flips any meeting stuck at `running` to `failed` at app startup,
    /// mirroring `transient_sink::sweep_stale_transient_files` -- covers a
    /// crash/quit mid-diarization so the column can never be silently stuck
    /// forever. Deliberately excludes `pending`: that's also the default for
    /// meetings that never attempted diarization at all (e.g. backfilled by
    /// migration), and mass-flipping those to `failed` would mislabel every
    /// pre-existing meeting as a failed diarization run. Returns the affected
    /// meeting ids so the caller can dispatch each one's now-overdue
    /// `transcription.completed` webhook -- under the deferred-dispatch
    /// design (see `webhooks::dispatcher::dispatch_transcription_completed_webhook`),
    /// nothing else ever will.
    pub async fn sweep_stale_diarization_status(
        pool: &SqlitePool,
    ) -> Result<Vec<String>, SqlxError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "UPDATE meetings SET diarization_status = 'failed' WHERE diarization_status = 'running' RETURNING id",
        )
        .fetch_all(pool)
        .await?;

        Ok(rows.into_iter().map(|(id,)| id).collect())
    }

    /// Get meeting transcripts with pagination support
    pub async fn get_meeting_transcripts_paginated(
        pool: &SqlitePool,
        meeting_id: &str,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<Transcript>, i64), SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        // Get total count of transcripts for this meeting
        let total: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?"
        )
        .bind(meeting_id)
        .fetch_one(pool)
        .await?;

        // Get paginated transcripts ordered by audio_start_time
        let transcripts = sqlx::query_as::<_, Transcript>(
            "SELECT * FROM transcripts
             WHERE meeting_id = ?
             ORDER BY audio_start_time ASC
             LIMIT ? OFFSET ?"
        )
        .bind(meeting_id)
        .bind(limit)
        .bind(offset)
        .fetch_all(pool)
        .await?;

        Ok((transcripts, total.0))
    }

    /// Get all transcripts for a meeting, ordered for chronological rendering
    /// (e.g. the `meeting.md` export). Unlike `get_meeting`, this is not paginated
    /// and does not also fetch meeting details.
    pub async fn get_all_meeting_transcripts(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<Transcript>, SqlxError> {
        sqlx::query_as::<_, Transcript>(
            "SELECT * FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    pub async fn update_meeting_title(
        pool: &SqlitePool,
        meeting_id: &str,
        new_title: &str,
    ) -> Result<bool, SqlxError> {
        if meeting_id.trim().is_empty() {
            return Err(SqlxError::Protocol(
                "meeting_id cannot be empty".to_string(),
            ));
        }

        let mut conn = pool.acquire().await?;
        let mut transaction = conn.begin().await?;

        let now = Utc::now().naive_utc();

        let rows_affected =
            sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
                .bind(new_title)
                .bind(now)
                .bind(meeting_id)
                .execute(&mut *transaction)
                .await?;
        if rows_affected.rows_affected() == 0 {
            transaction.rollback().await?;
            return Ok(false);
        }
        // Dormant: records nothing unless sync is on.
        journal::record_upsert(&mut transaction, ObjectKind::Meeting, &journal::ids::meeting(meeting_id)).await?;
        transaction.commit().await?;
        Ok(true)
    }

    pub async fn update_meeting_name(
        pool: &SqlitePool,
        meeting_id: &str,
        new_title: &str,
    ) -> Result<bool, SqlxError> {
        let mut transaction = pool.begin().await?;
        let now = Utc::now();

        // Update meetings table
        let meeting_update =
            sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
                .bind(new_title)
                .bind(now)
                .bind(meeting_id)
                .execute(&mut *transaction)
                .await?;

        if meeting_update.rows_affected() == 0 {
            transaction.rollback().await?;
            return Ok(false); // Meeting not found
        }

        // Update transcript_chunks table
        sqlx::query("UPDATE transcript_chunks SET meeting_name = ? WHERE meeting_id = ?")
            .bind(new_title)
            .bind(meeting_id)
            .execute(&mut *transaction)
            .await?;

        journal::record_upsert(&mut transaction, ObjectKind::Meeting, &journal::ids::meeting(meeting_id)).await?;
        transaction.commit().await?;
        Ok(true)
    }
}

async fn delete_meeting_with_transaction(
    transaction: &mut SqliteConnection,
    meeting_id: &str,
) -> Result<bool, SqlxError> {
    // Check if meeting exists
    let meeting_exists: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(&mut *transaction)
        .await?;

    if meeting_exists.is_none() {
        error!("Meeting {} not found for deletion", meeting_id);
        return Ok(false);
    }

    // A person's delete is a tombstone for the meeting and everything under it. Read before the
    // rows go; records nothing unless sync is on.
    journal::record_meeting_deleted(&mut *transaction, meeting_id).await?;

    // Delete from related tables in proper order
    // 1. Delete from transcript_chunks
    sqlx::query("DELETE FROM transcript_chunks WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 2. Delete from summary_processes, and the to-do ticks on its outcome
    sqlx::query("DELETE FROM outcome_ticks WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;
    sqlx::query("DELETE FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 3. Delete from transcripts
    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 4. Outcome deliveries keep a full copy of what was sent (outcome, notes,
    //    consent, possibly the transcript). The foreign key would only null the
    //    meeting id and keep that copy, so remove them with the meeting; this
    //    also stops any pending retry.
    sqlx::query("DELETE FROM webhook_deliveries WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 5. Finally, delete the meeting
    let result = sqlx::query("DELETE FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    Ok(result.rows_affected() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn insert_meeting_with_status(pool: &SqlitePool, id: &str, status: &str) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, diarization_status) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(format!("meeting {id}"))
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(status)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn only_interrupted_meetings_report_their_folder() {
        let pool = test_pool().await;
        for (id, status) in [("cut-off", "running"), ("done", "completed"), ("binned", "running")] {
            insert_meeting_with_status(&pool, id, status).await;
            sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
                .bind(format!("/recordings/{id}"))
                .bind(id)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("UPDATE meetings SET deleted_at = '2026-01-01T00:00:00Z' WHERE id = 'binned'")
            .execute(&pool)
            .await
            .unwrap();

        let folders = MeetingsRepository::interrupted_diarization_folders(&pool).await.unwrap();

        assert_eq!(folders, vec!["/recordings/cut-off".to_string()]);
    }

    async fn diarization_status_of(pool: &SqlitePool, id: &str) -> String {
        let row: (String,) = sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap();
        row.0
    }

    #[tokio::test]
    async fn sweep_reconciles_running_meetings_only() {
        let pool = test_pool().await;
        insert_meeting_with_status(&pool, "running-1", "running").await;
        insert_meeting_with_status(&pool, "pending-1", "pending").await;
        insert_meeting_with_status(&pool, "completed-1", "completed").await;

        let reconciled = MeetingsRepository::sweep_stale_diarization_status(&pool)
            .await
            .unwrap();

        assert_eq!(reconciled, vec!["running-1".to_string()]);
        assert_eq!(diarization_status_of(&pool, "running-1").await, "failed");
        // Pre-existing meetings that never attempted diarization must not be
        // mass-relabeled as failed -- only a meeting actually interrupted
        // mid-run (status = running) gets reconciled.
        assert_eq!(diarization_status_of(&pool, "pending-1").await, "pending");
        assert_eq!(diarization_status_of(&pool, "completed-1").await, "completed");
    }

    #[tokio::test]
    async fn sweep_is_a_noop_when_nothing_is_stuck_running() {
        let pool = test_pool().await;
        insert_meeting_with_status(&pool, "pending-1", "pending").await;

        let reconciled = MeetingsRepository::sweep_stale_diarization_status(&pool)
            .await
            .unwrap();

        assert!(reconciled.is_empty());
    }

    #[tokio::test]
    async fn webhook_dispatch_claim_wins_exactly_once_per_meeting() {
        let pool = test_pool().await;
        insert_meeting_with_status(&pool, "meeting-1", "completed").await;

        let first =
            MeetingsRepository::try_claim_transcription_webhook_dispatch(&pool, "meeting-1")
                .await
                .unwrap();
        let second =
            MeetingsRepository::try_claim_transcription_webhook_dispatch(&pool, "meeting-1")
                .await
                .unwrap();

        assert!(first, "the first caller for a meeting must win the claim");
        assert!(
            !second,
            "a later caller for the same meeting must not also win the claim"
        );
    }

    #[tokio::test]
    async fn outcome_notification_claim_wins_exactly_once() {
        let pool = test_pool().await;
        insert_meeting_with_status(&pool, "m1", "completed").await;
        assert!(MeetingsRepository::try_claim_outcome_notification(&pool, "m1").await.unwrap());
        assert!(!MeetingsRepository::try_claim_outcome_notification(&pool, "m1").await.unwrap());
        assert!(!MeetingsRepository::try_claim_outcome_notification(&pool, "missing").await.unwrap());
    }

    #[tokio::test]
    async fn webhook_dispatch_claim_is_independent_per_meeting() {
        let pool = test_pool().await;
        insert_meeting_with_status(&pool, "meeting-a", "completed").await;
        insert_meeting_with_status(&pool, "meeting-b", "completed").await;

        let a = MeetingsRepository::try_claim_transcription_webhook_dispatch(&pool, "meeting-a")
            .await
            .unwrap();
        let b = MeetingsRepository::try_claim_transcription_webhook_dispatch(&pool, "meeting-b")
            .await
            .unwrap();

        assert!(a);
        assert!(b);
    }
}
