use crate::database::models::MicrosoftCalendarConnection;
use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};

pub struct MicrosoftCalendarRepository;

impl MicrosoftCalendarRepository {
    pub async fn get_connection(
        pool: &SqlitePool,
    ) -> Result<Option<MicrosoftCalendarConnection>, SqlxError> {
        sqlx::query_as::<_, MicrosoftCalendarConnection>(
            "SELECT * FROM microsoft_calendar_connection WHERE id = '1'",
        )
        .fetch_optional(pool)
        .await
    }

    /// Called once at the end of a successful connect flow, when a fresh
    /// refresh token is available. Token refreshes should use
    /// `update_access_token` instead so they don't clobber the stored
    /// refresh token with an absent one (Microsoft's refresh response doesn't
    /// always include a new one).
    pub async fn upsert_connection(
        pool: &SqlitePool,
        email: &str,
        access_token: &str,
        refresh_token: &str,
        token_expires_at: DateTime<Utc>,
        scope: &str,
    ) -> Result<(), SqlxError> {
        let now = Utc::now();

        sqlx::query(
            "INSERT INTO microsoft_calendar_connection
                (id, microsoft_account_email, access_token, refresh_token, token_expires_at, scope, connected_at)
             VALUES ('1', ?, ?, ?, ?, ?, ?)
             ON CONFLICT(id) DO UPDATE SET
                microsoft_account_email = excluded.microsoft_account_email,
                access_token = excluded.access_token,
                refresh_token = excluded.refresh_token,
                token_expires_at = excluded.token_expires_at,
                scope = excluded.scope,
                connected_at = excluded.connected_at",
        )
        .bind(email)
        .bind(access_token)
        .bind(refresh_token)
        .bind(token_expires_at)
        .bind(scope)
        .bind(now)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn update_access_token(
        pool: &SqlitePool,
        access_token: &str,
        token_expires_at: DateTime<Utc>,
    ) -> Result<(), SqlxError> {
        sqlx::query(
            "UPDATE microsoft_calendar_connection SET access_token = ?, token_expires_at = ? WHERE id = '1'",
        )
        .bind(access_token)
        .bind(token_expires_at)
        .execute(pool)
        .await?;

        Ok(())
    }

    pub async fn delete_connection(pool: &SqlitePool) -> Result<(), SqlxError> {
        sqlx::query("DELETE FROM microsoft_calendar_connection WHERE id = '1'")
            .execute(pool)
            .await?;

        Ok(())
    }
}
