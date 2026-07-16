use crate::database::models::Webhook;
use chrono::Utc;
use rand::RngCore;
use sqlx::{Error as SqlxError, SqlitePool};
use uuid::Uuid;

pub struct WebhooksRepository;

impl WebhooksRepository {
    /// 32 random bytes, hex-encoded, used as the HMAC signing secret for a webhook.
    pub fn generate_secret() -> String {
        let mut bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        hex::encode(bytes)
    }

    pub async fn create(
        pool: &SqlitePool,
        url: &str,
        description: Option<&str>,
        event_types: &[String],
        payload_mode: &str,
    ) -> Result<Webhook, SqlxError> {
        let id = format!("webhook-{}", Uuid::new_v4());
        let secret = Self::generate_secret();
        let event_types_json = serde_json::to_string(event_types)
            .map_err(|e| SqlxError::Protocol(format!("Failed to serialize event_types: {}", e)))?;
        let now = Utc::now();

        sqlx::query(
            "INSERT INTO webhooks (id, url, secret, description, event_types, enabled, payload_mode, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 1, ?, ?, ?)",
        )
        .bind(&id)
        .bind(url)
        .bind(&secret)
        .bind(description)
        .bind(&event_types_json)
        .bind(payload_mode)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await?;

        Self::get(pool, &id)
            .await?
            .ok_or_else(|| SqlxError::RowNotFound)
    }

    pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Webhook>, SqlxError> {
        sqlx::query_as::<_, Webhook>("SELECT * FROM webhooks WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
    }

    pub async fn list(pool: &SqlitePool) -> Result<Vec<Webhook>, SqlxError> {
        sqlx::query_as::<_, Webhook>("SELECT * FROM webhooks ORDER BY created_at DESC")
            .fetch_all(pool)
            .await
    }

    /// All enabled webhooks whose `event_types` JSON array contains `event_type`.
    /// Filters in Rust rather than a SQL LIKE/JSON query, matching the "SELECT * and
    /// filter in the layer above" convention already used elsewhere in this module.
    pub async fn find_enabled_for_event(
        pool: &SqlitePool,
        event_type: &str,
    ) -> Result<Vec<Webhook>, SqlxError> {
        let webhooks =
            sqlx::query_as::<_, Webhook>("SELECT * FROM webhooks WHERE enabled = 1")
                .fetch_all(pool)
                .await?;

        Ok(webhooks
            .into_iter()
            .filter(|w| {
                serde_json::from_str::<Vec<String>>(&w.event_types)
                    .map(|types| types.iter().any(|t| t == event_type))
                    .unwrap_or(false)
            })
            .collect())
    }

    pub async fn update(
        pool: &SqlitePool,
        id: &str,
        url: &str,
        description: Option<&str>,
        event_types: &[String],
        payload_mode: &str,
    ) -> Result<bool, SqlxError> {
        let event_types_json = serde_json::to_string(event_types)
            .map_err(|e| SqlxError::Protocol(format!("Failed to serialize event_types: {}", e)))?;
        let now = Utc::now();

        let result = sqlx::query(
            "UPDATE webhooks SET url = ?, description = ?, event_types = ?, payload_mode = ?, updated_at = ? WHERE id = ?",
        )
        .bind(url)
        .bind(description)
        .bind(&event_types_json)
        .bind(payload_mode)
        .bind(now)
        .bind(id)
        .execute(pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }

    pub async fn set_enabled(
        pool: &SqlitePool,
        id: &str,
        enabled: bool,
    ) -> Result<bool, SqlxError> {
        let now = Utc::now();
        let result = sqlx::query("UPDATE webhooks SET enabled = ?, updated_at = ? WHERE id = ?")
            .bind(enabled)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;

        Ok(result.rows_affected() > 0)
    }

    pub async fn regenerate_secret(
        pool: &SqlitePool,
        id: &str,
    ) -> Result<Option<String>, SqlxError> {
        let secret = Self::generate_secret();
        let now = Utc::now();

        let result = sqlx::query("UPDATE webhooks SET secret = ?, updated_at = ? WHERE id = ?")
            .bind(&secret)
            .bind(now)
            .bind(id)
            .execute(pool)
            .await?;

        if result.rows_affected() == 0 {
            Ok(None)
        } else {
            Ok(Some(secret))
        }
    }

    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, SqlxError> {
        let result = sqlx::query("DELETE FROM webhooks WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;

        Ok(result.rows_affected() > 0)
    }
}
