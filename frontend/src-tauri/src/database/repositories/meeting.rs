use crate::api::{MeetingDetails, MeetingTranscript};
use crate::database::models::{MeetingModel, Transcript};
use crate::database::repositories::speaker::SpeakersRepository;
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
            sqlx::query_as("SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, state, intent_source, intent_at, failure_reason, finalizing_stage FROM meetings WHERE id = ?")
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
            "SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, state, intent_source, intent_at, failure_reason, finalizing_stage FROM meetings ORDER BY created_at DESC LIMIT ? OFFSET ?",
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
            sqlx::query_as("SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, state, intent_source, intent_at, failure_reason, finalizing_stage FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(pool)
                .await?;

        Ok(meeting)
    }

    /// Read the current lifecycle state of a meeting. Returns the `state`
    /// column exactly as stored (`intended | capturing | finalizing | saved |
    /// failed | stopped`), or `None` if the row exists but the state column
    /// is NULL (pre-migration row the backfill missed — treat as inconclusive).
    /// Reader-only; `StateStore` (T2) owns writes.
    pub async fn get_lifecycle_state(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<String>, SqlxError> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT state FROM meetings WHERE id = ?")
                .bind(meeting_id)
                .fetch_optional(pool)
                .await?;
        Ok(row.and_then(|(state,)| state))
    }

    /// Read the most-recently-created meeting that is still in a live state
    /// (`intended | capturing | finalizing`). Used by the frontend projection
    /// to prime its `RecordingStatus` on mount so a refresh mid-`capturing`
    /// doesn't silently reset to idle. Reader-only.
    pub async fn get_current_live_meeting(
        pool: &SqlitePool,
    ) -> Result<Option<MeetingModel>, SqlxError> {
        sqlx::query_as::<_, MeetingModel>(
            "SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, state, intent_source, intent_at, failure_reason, finalizing_stage \
             FROM meetings \
             WHERE state IN ('intended', 'capturing', 'finalizing') \
             ORDER BY created_at DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await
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

    // Delete from related tables in proper order
    // 1. Delete from transcript_chunks
    sqlx::query("DELETE FROM transcript_chunks WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 2. Delete from summary_processes
    sqlx::query("DELETE FROM summary_processes WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 3. Delete from transcripts
    sqlx::query("DELETE FROM transcripts WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;

    // 4. Finally, delete the meeting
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

    async fn insert_bare_meeting(
        pool: &SqlitePool,
        id: &str,
        started_at: Option<&str>,
        ended_at: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, diarization_status, started_at, ended_at) VALUES (?, ?, ?, ?, 'pending', ?, ?)",
        )
        .bind(id)
        .bind(format!("meeting {id}"))
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(started_at)
        .bind(ended_at)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn lifecycle_row(pool: &SqlitePool, id: &str) -> (Option<String>, Option<String>) {
        sqlx::query_as::<_, (Option<String>, Option<String>)>(
            "SELECT state, failure_reason FROM meetings WHERE id = ?",
        )
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    // The migration itself runs against the fresh in-memory pool, so we can
    // only assert the *shape* of new rows through it. To exercise backfill we
    // insert rows that look like each pre-migration shape and then re-run the
    // three UPDATEs the migration performs on rows the ADD COLUMN left with
    // NULL state.
    async fn run_backfill(pool: &SqlitePool) {
        sqlx::query(
            "UPDATE meetings SET state = 'saved' WHERE state IS NULL AND ended_at IS NOT NULL",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "UPDATE meetings SET state = 'failed', failure_reason = 'unknown' WHERE state IS NULL AND (ended_at IS NULL)",
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn backfill_covers_all_three_pre_migration_row_shapes() {
        let pool = test_pool().await;

        // Simulate rows that existed before the T1 migration by inserting them
        // with state left NULL (which is what ADD COLUMN produces).
        insert_bare_meeting(&pool, "ended", Some("2026-08-01T10:00:00Z"), Some("2026-08-01T11:00:00Z")).await;
        insert_bare_meeting(&pool, "started-only", Some("2026-08-01T10:00:00Z"), None).await;
        insert_bare_meeting(&pool, "neither", None, None).await;

        run_backfill(&pool).await;

        assert_eq!(lifecycle_row(&pool, "ended").await, (Some("saved".into()), None));
        assert_eq!(
            lifecycle_row(&pool, "started-only").await,
            (Some("failed".into()), Some("unknown".into())),
            "a row with started_at but no ended_at is a mid-recording abort — surface as failed/unknown, not silently drop"
        );
        assert_eq!(
            lifecycle_row(&pool, "neither").await,
            (Some("failed".into()), Some("unknown".into())),
            "a row that never got off the ground still needs a state — Beat 2 forbids blank rows"
        );
    }

    #[tokio::test]
    async fn meeting_model_reads_new_lifecycle_columns_including_nulls() {
        let pool = test_pool().await;
        insert_bare_meeting(&pool, "row-1", None, None).await;

        let m = MeetingsRepository::get_meeting_metadata(&pool, "row-1")
            .await
            .unwrap()
            .expect("row exists");
        // Fresh insert without lifecycle values: every new column reads back as None.
        assert!(m.state.is_none());
        assert!(m.intent_source.is_none());
        assert!(m.intent_at.is_none());
        assert!(m.failure_reason.is_none());
        assert!(m.finalizing_stage.is_none());
    }

    #[tokio::test]
    async fn get_lifecycle_state_reads_populated_state() {
        let pool = test_pool().await;
        insert_bare_meeting(&pool, "row-1", None, Some("2026-08-01T11:00:00Z")).await;
        run_backfill(&pool).await;

        let state = MeetingsRepository::get_lifecycle_state(&pool, "row-1")
            .await
            .unwrap();
        assert_eq!(state, Some("saved".into()));

        // Missing row surfaces as None (not an error).
        let missing = MeetingsRepository::get_lifecycle_state(&pool, "does-not-exist")
            .await
            .unwrap();
        assert!(missing.is_none());
    }

    #[tokio::test]
    async fn get_current_live_meeting_picks_the_most_recent_live_row() {
        let pool = test_pool().await;
        // Two live rows and one terminal row: the projection must find the
        // newest live row so a refresh mid-capturing sees `capturing`, not idle.
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, diarization_status, state) VALUES ('older-live', 't', ?, ?, 'pending', 'intended'), ('newer-live', 't', ?, ?, 'pending', 'capturing'), ('terminal', 't', ?, ?, 'pending', 'saved')",
        )
        .bind(chrono::Utc::now() - chrono::Duration::seconds(60))
        .bind(chrono::Utc::now() - chrono::Duration::seconds(60))
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now())
        .bind(chrono::Utc::now() + chrono::Duration::seconds(60))
        .bind(chrono::Utc::now() + chrono::Duration::seconds(60))
        .execute(&pool)
        .await
        .unwrap();

        let live = MeetingsRepository::get_current_live_meeting(&pool)
            .await
            .unwrap()
            .expect("a live meeting is available");
        assert_eq!(live.id, "newer-live");
        assert_eq!(live.state.as_deref(), Some("capturing"));
    }
}
