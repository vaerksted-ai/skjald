use crate::database::models::Webhook;
use crate::database::repositories::tag::{TagError, TagsRepository};
use chrono::Utc;
use rand::RngCore;
use sqlx::{Error as SqlxError, SqlitePool};
use uuid::Uuid;

pub struct WebhooksRepository;

pub const OUTCOME_CREATED: &str = "outcome.created";
pub const OUTCOME_UPDATED: &str = "outcome.updated";

fn payload_mode_for(send_transcript: bool) -> &'static str {
    if send_transcript {
        "full_content"
    } else {
        "metadata_only"
    }
}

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

    /// Creates a v2 destination: a named webhook subscribed to the outcome
    /// events. `send_transcript` is stored as `payload_mode` (`full_content`
    /// includes the transcript, `metadata_only` leaves it out).
    ///
    /// `secret` is the one generated for (and shown on) the New webhook form,
    /// so the test send and the saved destination sign with the same key.
    /// `None` generates a fresh one.
    pub async fn create_destination(
        pool: &SqlitePool,
        name: &str,
        url: &str,
        secret: Option<&str>,
        send_transcript: bool,
        send_consent: bool,
    ) -> Result<Webhook, SqlxError> {
        let webhook = Self::create(
            pool,
            url,
            None,
            &[OUTCOME_CREATED.to_string(), OUTCOME_UPDATED.to_string()],
            payload_mode_for(send_transcript),
        )
        .await?;
        let secret = secret.map(str::to_owned).unwrap_or(webhook.secret.clone());
        sqlx::query("UPDATE webhooks SET name = ?, send_consent = ?, secret = ? WHERE id = ?")
            .bind(name.trim())
            .bind(send_consent)
            .bind(&secret)
            .bind(&webhook.id)
            .execute(pool)
            .await?;
        Self::get(pool, &webhook.id).await?.ok_or(SqlxError::RowNotFound)
    }

    pub async fn update_destination(
        pool: &SqlitePool,
        id: &str,
        name: &str,
        url: &str,
        send_transcript: bool,
        send_consent: bool,
    ) -> Result<bool, SqlxError> {
        let result = sqlx::query(
            "UPDATE webhooks SET name = ?, url = ?, payload_mode = ?, send_consent = ?, updated_at = ? WHERE id = ?",
        )
        .bind(name.trim())
        .bind(url)
        .bind(payload_mode_for(send_transcript))
        .bind(send_consent)
        .bind(Utc::now())
        .bind(id)
        .execute(pool)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Makes this destination send automatically for `tag` (created if new),
    /// taking the tag away from any other destination first -- a tag holds at
    /// most one rule. `None` clears this destination's rule.
    pub async fn set_auto_tag(
        pool: &SqlitePool,
        id: &str,
        tag: Option<&str>,
    ) -> Result<Option<Webhook>, SqlxError> {
        let tag = match tag.map(str::trim).filter(|t| !t.is_empty()) {
            Some(name) => Some(
                TagsRepository::ensure(pool, name)
                    .await
                    .map_err(|e| match e {
                        TagError::Db(e) => e,
                        other => SqlxError::Protocol(other.to_string()),
                    })?
                    .name,
            ),
            None => None,
        };
        let mut tx = pool.begin().await?;
        if let Some(tag) = &tag {
            sqlx::query("UPDATE webhooks SET auto_tag = NULL, updated_at = ? WHERE auto_tag = ? AND id != ?")
                .bind(Utc::now())
                .bind(tag)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        let result = sqlx::query("UPDATE webhooks SET auto_tag = ?, updated_at = ? WHERE id = ?")
            .bind(&tag)
            .bind(Utc::now())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        if result.rows_affected() == 0 {
            return Ok(None);
        }
        Self::get(pool, id).await
    }

    /// The enabled destination whose rule is `tag`, if any.
    pub async fn find_by_auto_tag(pool: &SqlitePool, tag: &str) -> Result<Option<Webhook>, SqlxError> {
        sqlx::query_as::<_, Webhook>("SELECT * FROM webhooks WHERE auto_tag = ? AND enabled = 1")
            .bind(tag)
            .fetch_optional(pool)
            .await
    }

    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, SqlxError> {
        let result = sqlx::query("DELETE FROM webhooks WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;

        Ok(result.rows_affected() > 0)
    }
}
