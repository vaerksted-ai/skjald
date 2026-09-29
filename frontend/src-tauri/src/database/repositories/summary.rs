use crate::database::models::SummaryProcess;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::SqlitePool;
use tracing::{error, info as log_info};

pub struct SummaryProcessesRepository;

impl SummaryProcessesRepository {
    /// Retrieves the current summary process state for a given meeting ID.
    pub async fn get_summary_data(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<SummaryProcess>, sqlx::Error> {
        sqlx::query_as::<_, SummaryProcess>("SELECT * FROM summary_processes WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
    }

    pub async fn update_meeting_summary(
        pool: &SqlitePool,
        meeting_id: &str,
        summary: &Value,
    ) -> Result<bool, sqlx::Error> {
        let mut transaction = pool.begin().await?;

        let meeting_exists: bool = sqlx::query("SELECT 1 FROM meetings WHERE id = ?")
            .bind(meeting_id)
            .fetch_optional(&mut *transaction)
            .await?
            .is_some();

        if !meeting_exists {
            log_info!(
                "Attempted to save summary for a non-existent meeting_id: {}",
                meeting_id
            );
            transaction.rollback().await?;
            return Ok(false);
        }

        let result_json = serde_json::to_string(summary);
        if result_json.is_err() {
            error!("Can't convert the json to string for saving to Database");
            transaction.rollback().await?;
            return Ok(false);
        }
        let now = Utc::now();

        // Upsert: a meeting can have its summary hand-edited/drafted before any AI
        // generation ever ran, in which case no summary_processes row exists yet.
        // A plain UPDATE would silently match zero rows in that case.
        // A user save supersedes a finished attempt, so a stale failed/cancelled status and its
        // error are reset; a PENDING row is left alone so the running attempt's compare-and-set
        // on completion still succeeds.
        sqlx::query(
            r#"
            INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result)
            VALUES (?, 'completed', ?, ?, ?)
            ON CONFLICT(meeting_id) DO UPDATE SET
                result = excluded.result,
                updated_at = excluded.updated_at,
                status = CASE WHEN LOWER(status) = 'pending' THEN status ELSE 'completed' END,
                error = CASE WHEN LOWER(status) = 'pending' THEN error ELSE NULL END
            "#,
        )
        .bind(meeting_id)
        .bind(now)
        .bind(now)
        .bind(&result_json.unwrap())
        .execute(&mut *transaction)
        .await?;

        sqlx::query("UPDATE meetings SET updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(meeting_id)
            .execute(&mut *transaction)
            .await?;

        transaction.commit().await?;

        log_info!(
            "Successfully updated summary and timestamp for meeting_id: {}",
            meeting_id
        );
        Ok(true)
    }

    pub async fn get_summary_data_for_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Option<SummaryProcess>, sqlx::Error> {
        // No JOIN against transcript_chunks: a summary can exist (hand-written notes,
        // or saved before any transcript was ever chunked) for a meeting that has no
        // transcript_chunks row at all.
        sqlx::query_as::<_, SummaryProcess>(
            "SELECT * FROM summary_processes WHERE meeting_id = ?",
        )
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
    }

    pub async fn create_or_reset_process(
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
    ) -> Result<(), sqlx::Error> {
        log_info!(
            "Creating or resetting summary process for meeting_id: {}",
            meeting_id
        );
        sqlx::query(
            r#"
            INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, start_time, result, error)
            VALUES (?, 'PENDING', ?, ?, ?, NULL, NULL)
            ON CONFLICT(meeting_id) DO UPDATE SET
                status = 'PENDING',
                updated_at = excluded.updated_at,
                start_time = excluded.start_time,
                result_backup = result,
                result_backup_timestamp = excluded.updated_at,
                result = result,
                error = NULL
            "#
        )
        .bind(meeting_id)
        .bind(started_at)
        .bind(started_at)
        .bind(started_at)
        .execute(pool)
        .await?;
        log_info!(
            "Backed up existing summary before regeneration for meeting_id: {}",
            meeting_id
        );
        Ok(())
    }

    pub async fn update_process_completed(
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
        result: Value,
        chunk_count: i64,
        processing_time: f64,
    ) -> Result<bool, sqlx::Error> {
        let now = Utc::now();
        let result_str = serde_json::to_string(&result)
            .map_err(|e| sqlx::Error::Protocol(format!("Failed to serialize result: {}", e)))?;

        let update = sqlx::query(
            r#"
            UPDATE summary_processes
            SET status = 'completed', result = ?, updated_at = ?, end_time = ?, chunk_count = ?, processing_time = ?, error = NULL, result_backup = NULL, result_backup_timestamp = NULL
            WHERE meeting_id = ? AND start_time = ? AND LOWER(status) = 'pending'
            "#
        )
        .bind(result_str)
        .bind(now)
        .bind(now)
        .bind(chunk_count)
        .bind(processing_time)
        .bind(meeting_id)
        .bind(started_at)
        .execute(pool)
        .await?;
        Ok(update.rows_affected() == 1)
    }

    pub async fn update_process_failed(
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
        error: &str,
    ) -> Result<bool, sqlx::Error> {
        let now = Utc::now();

        let update = sqlx::query(
            r#"
            UPDATE summary_processes
            SET
                status = 'failed',
                error = ?,
                updated_at = ?,
                end_time = ?,
                result = COALESCE(result_backup, result),
                result_backup = NULL,
                result_backup_timestamp = NULL
            WHERE meeting_id = ? AND start_time = ? AND LOWER(status) = 'pending'
            "#,
        )
        .bind(error)
        .bind(now)
        .bind(now)
        .bind(meeting_id)
        .bind(started_at)
        .execute(pool)
        .await?;
        Ok(update.rows_affected() == 1)
    }

    pub async fn update_process_cancelled(
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
    ) -> Result<bool, sqlx::Error> {
        let now = Utc::now();

        let update = sqlx::query(
            r#"
            UPDATE summary_processes
            SET
                status = 'cancelled',
                updated_at = ?,
                end_time = ?,
                error = 'Generation was cancelled by user',
                result = COALESCE(result_backup, result),
                result_backup = NULL,
                result_backup_timestamp = NULL
            WHERE meeting_id = ? AND start_time = ? AND LOWER(status) = 'pending'
            "#,
        )
        .bind(now)
        .bind(now)
        .bind(meeting_id)
        .bind(started_at)
        .execute(pool)
        .await?;
        Ok(update.rows_affected() == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(
            "CREATE TABLE summary_processes (
                meeting_id TEXT PRIMARY KEY,
                status TEXT NOT NULL,
                created_at TEXT,
                updated_at TEXT,
                start_time TEXT,
                result TEXT,
                result_backup TEXT,
                result_backup_timestamp TEXT,
                end_time TEXT,
                chunk_count INTEGER,
                processing_time REAL,
                error TEXT
            )",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    async fn seed_pending(
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
        result: Option<&str>,
        result_backup: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO summary_processes (
                meeting_id, status, created_at, updated_at, start_time, result, result_backup
            ) VALUES (?, 'PENDING', ?, ?, ?, ?, ?)",
        )
        .bind(meeting_id)
        .bind(started_at)
        .bind(started_at)
        .bind(started_at)
        .bind(result)
        .bind(result_backup)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn terminal_compare_and_set_preserves_first_writer() {
        let pool = test_pool().await;
        let completed_start = Utc::now();
        seed_pending(&pool, "completed-first", completed_start, None, None).await;
        assert!(
            SummaryProcessesRepository::update_process_completed(
                &pool,
                "completed-first",
                completed_start,
                json!({"markdown": "completed"}),
                1,
                1.0,
            )
            .await
            .unwrap()
        );
        assert!(
            !SummaryProcessesRepository::update_process_cancelled(
                &pool,
                "completed-first",
                completed_start,
            )
            .await
            .unwrap()
        );
        let completed_status: String = sqlx::query_scalar(
            "SELECT status FROM summary_processes WHERE meeting_id = 'completed-first'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(completed_status, "completed");

        let cancelled_start = completed_start + chrono::Duration::nanoseconds(1);
        let previous = r#"{"markdown":"previous"}"#;
        seed_pending(
            &pool,
            "cancelled-first",
            cancelled_start,
            Some(previous),
            Some(previous),
        )
        .await;
        assert!(
            SummaryProcessesRepository::update_process_cancelled(
                &pool,
                "cancelled-first",
                cancelled_start,
            )
            .await
            .unwrap()
        );
        assert!(
            !SummaryProcessesRepository::update_process_completed(
                &pool,
                "cancelled-first",
                cancelled_start,
                json!({"markdown": "completed"}),
                1,
                1.0,
            )
            .await
            .unwrap()
        );
        let cancelled: (String, String) = sqlx::query_as(
            "SELECT status, result FROM summary_processes WHERE meeting_id = 'cancelled-first'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(cancelled, ("cancelled".to_string(), previous.to_string()));
    }

    #[tokio::test]
    async fn cancelled_compare_and_set_rejects_stale_start_time() {
        let pool = test_pool().await;
        let current_start = Utc::now();
        seed_pending(&pool, "stale-cancel", current_start, None, None).await;
        assert!(
            !SummaryProcessesRepository::update_process_cancelled(
                &pool,
                "stale-cancel",
                current_start - chrono::Duration::nanoseconds(1),
            )
            .await
            .unwrap()
        );
        let status: String =
            sqlx::query_scalar("SELECT status FROM summary_processes WHERE meeting_id = 'stale-cancel'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "PENDING");
    }

    async fn seed_meeting(pool: &SqlitePool, meeting_id: &str) {
        sqlx::query("CREATE TABLE IF NOT EXISTS meetings (id TEXT PRIMARY KEY, updated_at TEXT)")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT OR IGNORE INTO meetings (id) VALUES (?)")
            .bind(meeting_id)
            .execute(pool)
            .await
            .unwrap();
    }

    async fn row(pool: &SqlitePool, meeting_id: &str) -> (String, Option<String>, Option<String>, bool) {
        let (status, result, error, has_start): (String, Option<String>, Option<String>, i64) =
            sqlx::query_as(
                "SELECT status, result, error, start_time IS NOT NULL
                 FROM summary_processes WHERE meeting_id = ?",
            )
            .bind(meeting_id)
            .fetch_one(pool)
            .await
            .unwrap();
        (status, result, error, has_start == 1)
    }

    #[tokio::test]
    async fn saving_notes_before_any_generation_creates_a_completed_row() {
        let pool = test_pool().await;
        seed_meeting(&pool, "m").await;
        assert!(
            SummaryProcessesRepository::update_meeting_summary(&pool, "m", &json!({"markdown": "notes"}))
                .await
                .unwrap()
        );
        let (status, result, error, has_start) = row(&pool, "m").await;
        assert_eq!(status, "completed");
        assert_eq!(result.as_deref(), Some(r#"{"markdown":"notes"}"#));
        assert_eq!(error, None);
        assert!(!has_start);
    }

    #[tokio::test]
    async fn saving_after_a_finished_attempt_resets_its_stale_status_and_error() {
        let pool = test_pool().await;
        seed_meeting(&pool, "m").await;
        let started = Utc::now();
        seed_pending(&pool, "m", started, Some(r#"{"markdown":"old"}"#), None).await;
        assert!(
            SummaryProcessesRepository::update_process_failed(&pool, "m", started, "model exploded")
                .await
                .unwrap()
        );
        let (status, _, error, _) = row(&pool, "m").await;
        assert_eq!((status.as_str(), error.as_deref()), ("failed", Some("model exploded")));

        SummaryProcessesRepository::update_meeting_summary(&pool, "m", &json!({"markdown": "edited"}))
            .await
            .unwrap();
        let (status, result, error, has_start) = row(&pool, "m").await;
        assert_eq!(status, "completed");
        assert_eq!(result.as_deref(), Some(r#"{"markdown":"edited"}"#));
        assert_eq!(error, None);
        assert!(has_start, "the attempt's start token is kept");
    }

    #[tokio::test]
    async fn saving_notes_while_generating_does_not_disturb_the_running_attempt() {
        let pool = test_pool().await;
        seed_meeting(&pool, "m").await;
        let started = Utc::now();
        seed_pending(&pool, "m", started, Some(r#"{"markdown":"draft"}"#), Some(r#"{"markdown":"draft"}"#)).await;

        SummaryProcessesRepository::update_meeting_summary(&pool, "m", &json!({"markdown": "typed meanwhile"}))
            .await
            .unwrap();
        let (status, result, _, has_start) = row(&pool, "m").await;
        assert_eq!(status, "PENDING");
        assert_eq!(result.as_deref(), Some(r#"{"markdown":"typed meanwhile"}"#));
        assert!(has_start);

        assert!(
            SummaryProcessesRepository::update_process_completed(
                &pool,
                "m",
                started,
                json!({"markdown": "generated"}),
                1,
                1.0,
            )
            .await
            .unwrap(),
            "the attempt must still be able to complete"
        );
    }

    #[tokio::test]
    async fn cleared_notes_can_be_saved_and_stay_saved() {
        let pool = test_pool().await;
        seed_meeting(&pool, "m").await;
        SummaryProcessesRepository::update_meeting_summary(&pool, "m", &json!({"markdown": "notes"}))
            .await
            .unwrap();
        SummaryProcessesRepository::update_meeting_summary(&pool, "m", &json!({"markdown": ""}))
            .await
            .unwrap();
        let (status, result, _, _) = row(&pool, "m").await;
        assert_eq!(status, "completed");
        assert_eq!(result.as_deref(), Some(r#"{"markdown":""}"#));
    }
}
