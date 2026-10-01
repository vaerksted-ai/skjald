//! The `app_settings` key/value table: small string settings kept in the database
//! (consent region, announce switch, retention schedule).

use chrono::Utc;
use sqlx::SqlitePool;

pub async fn get_setting(pool: &SqlitePool, key: &str) -> Option<String> {
    sqlx::query_as::<_, (String,)>("SELECT value FROM app_settings WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|r| r.0)
}

pub async fn set_setting(pool: &SqlitePool, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(Utc::now())
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn a_setting_is_read_back_and_overwritten() {
        let pool = test_pool().await;
        assert_eq!(get_setting(&pool, "k").await, None);
        set_setting(&pool, "k", "a").await.unwrap();
        set_setting(&pool, "k", "b").await.unwrap();
        assert_eq!(get_setting(&pool, "k").await.as_deref(), Some("b"));
    }
}
