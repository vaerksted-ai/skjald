use crate::database::models::WebhookDelivery;
use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};
use uuid::Uuid;

pub struct WebhookDeliveriesRepository;

impl WebhookDeliveriesRepository {
    pub async fn create_pending(
        pool: &SqlitePool,
        webhook_id: &str,
        event_type: &str,
        payload: &str,
        payload_mode: &str,
    ) -> Result<WebhookDelivery, SqlxError> {
        let id = format!("delivery-{}", Uuid::new_v4());
        let now = Utc::now();

        sqlx::query(
            "INSERT INTO webhook_deliveries
                (id, webhook_id, event_type, payload, payload_mode, status, attempt_count, max_attempts, next_retry_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 'pending', 0, 5, ?, ?, ?)",
        )
        .bind(&id)
        .bind(webhook_id)
        .bind(event_type)
        .bind(payload)
        .bind(payload_mode)
        .bind(now)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await?;

        Self::get(pool, &id).await?.ok_or(SqlxError::RowNotFound)
    }

    pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<WebhookDelivery>, SqlxError> {
        sqlx::query_as::<_, WebhookDelivery>("SELECT * FROM webhook_deliveries WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
    }

    pub async fn list(
        pool: &SqlitePool,
        webhook_id: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<WebhookDelivery>, i64), SqlxError> {
        let (deliveries, total) = match webhook_id {
            Some(webhook_id) => {
                let total: (i64,) = sqlx::query_as(
                    "SELECT COUNT(*) FROM webhook_deliveries WHERE webhook_id = ?",
                )
                .bind(webhook_id)
                .fetch_one(pool)
                .await?;

                let rows = sqlx::query_as::<_, WebhookDelivery>(
                    "SELECT * FROM webhook_deliveries WHERE webhook_id = ? ORDER BY created_at DESC LIMIT ? OFFSET ?",
                )
                .bind(webhook_id)
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await?;

                (rows, total.0)
            }
            None => {
                let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM webhook_deliveries")
                    .fetch_one(pool)
                    .await?;

                let rows = sqlx::query_as::<_, WebhookDelivery>(
                    "SELECT * FROM webhook_deliveries ORDER BY created_at DESC LIMIT ? OFFSET ?",
                )
                .bind(limit)
                .bind(offset)
                .fetch_all(pool)
                .await?;

                (rows, total.0)
            }
        };

        Ok((deliveries, total))
    }

    /// All deliveries still eligible for a retry attempt (crash-safe resume: scanned
    /// once at startup, and again after each failed attempt schedules the next one).
    pub async fn find_due_for_retry(
        pool: &SqlitePool,
    ) -> Result<Vec<WebhookDelivery>, SqlxError> {
        sqlx::query_as::<_, WebhookDelivery>(
            "SELECT * FROM webhook_deliveries WHERE status = 'pending' ORDER BY created_at ASC",
        )
        .fetch_all(pool)
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_attempt(
        pool: &SqlitePool,
        id: &str,
        status: &str,
        attempt_count: i64,
        next_retry_at: Option<DateTime<Utc>>,
        last_error: Option<&str>,
        response_status_code: Option<i64>,
        response_body_snippet: Option<&str>,
    ) -> Result<(), SqlxError> {
        let now = Utc::now();
        let delivered_at = if status == "success" { Some(now) } else { None };

        sqlx::query(
            "UPDATE webhook_deliveries
             SET status = ?, attempt_count = ?, next_retry_at = ?, last_error = ?,
                 response_status_code = ?, response_body_snippet = ?, updated_at = ?, delivered_at = COALESCE(?, delivered_at)
             WHERE id = ?",
        )
        .bind(status)
        .bind(attempt_count)
        .bind(next_retry_at)
        .bind(last_error)
        .bind(response_status_code)
        .bind(response_body_snippet)
        .bind(now)
        .bind(delivered_at)
        .bind(id)
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Resets a terminally-failed delivery back to pending for an immediate manual retry.
    pub async fn reset_for_manual_retry(pool: &SqlitePool, id: &str) -> Result<bool, SqlxError> {
        let now = Utc::now();
        let result = sqlx::query(
            "UPDATE webhook_deliveries
             SET status = 'pending', next_retry_at = ?, updated_at = ?
             WHERE id = ? AND status = 'failed'",
        )
        .bind(now)
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }
}
