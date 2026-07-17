use crate::database::models::LocalApiSettings;
use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct LocalApiSettingsRepository;

impl LocalApiSettingsRepository {
    pub async fn get(pool: &SqlitePool) -> Result<Option<LocalApiSettings>, SqlxError> {
        sqlx::query_as::<_, LocalApiSettings>("SELECT * FROM local_api_settings WHERE id = '1'")
            .fetch_optional(pool)
            .await
    }

    pub async fn set_enabled(pool: &SqlitePool, enabled: bool) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO local_api_settings (id, enabled) VALUES ('1', ?)
             ON CONFLICT(id) DO UPDATE SET enabled = excluded.enabled",
        )
        .bind(enabled)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn set_port(pool: &SqlitePool, port: i64) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO local_api_settings (id, port) VALUES ('1', ?)
             ON CONFLICT(id) DO UPDATE SET port = excluded.port",
        )
        .bind(port)
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Persists only the SHA-256 hash of a freshly generated key — the plaintext
    /// is returned to the caller once and never stored.
    pub async fn set_hashed_key(pool: &SqlitePool, hashed_key: &str) -> Result<(), SqlxError> {
        let now = Utc::now();

        sqlx::query(
            "INSERT INTO local_api_settings (id, hashed_api_key, key_created_at) VALUES ('1', ?, ?)
             ON CONFLICT(id) DO UPDATE SET hashed_api_key = excluded.hashed_api_key, key_created_at = excluded.key_created_at",
        )
        .bind(hashed_key)
        .bind(now)
        .execute(pool)
        .await?;

        Ok(())
    }
}
