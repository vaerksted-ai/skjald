//! Token storage: the `google_calendar_connection` and `microsoft_calendar_connection` tables
//! (one row each, `id = '1'`). Plaintext, like the app's other stored keys: the tokens must be
//! read back to call the API and to refresh.

use super::types::Provider;
use chrono::{DateTime, Utc};
use sqlx::{Error, Row, SqlitePool};

#[derive(Debug, Clone)]
pub struct Connection {
    pub email: String,
    pub access_token: String,
    pub refresh_token: String,
    pub token_expires_at: DateTime<Utc>,
    pub scope: String,
    pub connected_at: DateTime<Utc>,
}

fn table(provider: Provider) -> (&'static str, &'static str) {
    match provider {
        Provider::Google => ("google_calendar_connection", "google_account_email"),
        Provider::Microsoft => ("microsoft_calendar_connection", "microsoft_account_email"),
    }
}

pub async fn get_connection(pool: &SqlitePool, provider: Provider) -> Result<Option<Connection>, Error> {
    let (table, email) = table(provider);
    let row = sqlx::query(&format!(
        "SELECT {email} AS email, access_token, refresh_token, token_expires_at, scope, connected_at \
         FROM {table} WHERE id = '1'"
    ))
    .fetch_optional(pool)
    .await?;
    row.map(|r| {
        Ok(Connection {
            email: r.try_get("email")?,
            access_token: r.try_get("access_token")?,
            refresh_token: r.try_get("refresh_token")?,
            token_expires_at: r.try_get("token_expires_at")?,
            scope: r.try_get("scope")?,
            connected_at: r.try_get("connected_at")?,
        })
    })
    .transpose()
}

/// At the end of a successful sign-in, when a fresh refresh token is in hand. A token refresh uses
/// `update_access_token` instead so it never replaces the refresh token with an absent one.
pub async fn upsert_connection(
    pool: &SqlitePool,
    provider: Provider,
    email: &str,
    access_token: &str,
    refresh_token: &str,
    token_expires_at: DateTime<Utc>,
    scope: &str,
) -> Result<(), Error> {
    let (table, email_col) = table(provider);
    sqlx::query(&format!(
        "INSERT INTO {table} (id, {email_col}, access_token, refresh_token, token_expires_at, scope, connected_at) \
         VALUES ('1', ?, ?, ?, ?, ?, ?) \
         ON CONFLICT(id) DO UPDATE SET \
            {email_col} = excluded.{email_col}, access_token = excluded.access_token, \
            refresh_token = excluded.refresh_token, token_expires_at = excluded.token_expires_at, \
            scope = excluded.scope, connected_at = excluded.connected_at"
    ))
    .bind(email)
    .bind(access_token)
    .bind(refresh_token)
    .bind(token_expires_at)
    .bind(scope)
    .bind(Utc::now())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update_access_token(
    pool: &SqlitePool,
    provider: Provider,
    access_token: &str,
    token_expires_at: DateTime<Utc>,
) -> Result<(), Error> {
    let (table, _) = table(provider);
    sqlx::query(&format!("UPDATE {table} SET access_token = ?, token_expires_at = ? WHERE id = '1'"))
        .bind(access_token)
        .bind(token_expires_at)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_connection(pool: &SqlitePool, provider: Provider) -> Result<(), Error> {
    let (table, _) = table(provider);
    sqlx::query(&format!("DELETE FROM {table} WHERE id = '1'")).execute(pool).await?;
    Ok(())
}
