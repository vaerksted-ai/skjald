//! Sync foundation (T-28; docs/SYNC_DESIGN.md). **Dormant.**
//!
//! Nothing in here runs unless the `sync_enabled` setting is `"true"`, and no code path, command or
//! screen sets it: the only writer is a test helper. With the setting absent (every database that
//! exists today) each call into this module costs one `SELECT` on `app_settings` and writes nothing,
//! so the app behaves exactly as it did before this module existed.
//!
//! - [`hlc`]: the hybrid logical clock (pure).
//! - [`journal`]: the change journal the write paths call, in the same transaction as their change.
//! - [`rules`]: the local-only eviction marker and the legal-hold rule as pure functions.
//! - [`crypto`]: the account data key, the encrypted envelope and the recovery code (docs/SYNC_CRYPTO.md).

pub mod crypto;
pub mod hlc;
pub mod journal;
pub mod rules;

#[cfg(test)]
mod write_paths_tests;

use sqlx::SqliteConnection;

/// `app_settings` key: `"true"` when sync is on. Absent means off. There is deliberately no setter
/// outside tests: the switch arrives with the sync UI.
pub const ENABLED_KEY: &str = "sync_enabled";
/// `app_settings` key: this installation's random sync device id (32 hex digits).
pub const DEVICE_ID_KEY: &str = "sync_device_id";
/// `app_settings` key: the last clock value this device issued.
pub const HLC_LAST_KEY: &str = "sync_hlc_last";

async fn read_setting(conn: &mut SqliteConnection, key: &str) -> Result<Option<String>, sqlx::Error> {
    Ok(sqlx::query_scalar::<_, String>("SELECT value FROM app_settings WHERE key = ?")
        .bind(key)
        .fetch_optional(conn)
        .await?)
}

pub(crate) async fn write_setting(conn: &mut SqliteConnection, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO app_settings (key, value, updated_at) VALUES (?, ?, ?)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(chrono::Utc::now())
    .execute(conn)
    .await?;
    Ok(())
}

/// True only when `sync_enabled` is `"true"`. A read error counts as off: a hiccup here must never
/// break the write path that asked.
pub async fn is_enabled(conn: &mut SqliteConnection) -> bool {
    matches!(read_setting(conn, ENABLED_KEY).await, Ok(Some(v)) if v == "true")
}

/// This installation's device id. Created on first use from the OS random source (never derived
/// from hardware, an account or the device name) and then kept. Only enabled code paths call this,
/// so a database that never syncs never gets one.
pub async fn device_id(conn: &mut SqliteConnection) -> Result<String, sqlx::Error> {
    if let Some(id) = read_setting(conn, DEVICE_ID_KEY).await?.filter(|v| is_device_id(v)) {
        return Ok(id);
    }
    write_setting(conn, DEVICE_ID_KEY, &uuid::Uuid::new_v4().simple().to_string()).await?;
    Ok(read_setting(conn, DEVICE_ID_KEY).await?.unwrap_or_default())
}

fn is_device_id(v: &str) -> bool {
    v.len() == 32 && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Called when the Skjald Cloud account is deleted (`cloud::account::delete_account`): stops sync on
/// this device and drops what was waiting to be pushed. Local data is kept. When sync was never on
/// it does nothing at all.
pub async fn stop_after_account_deleted(pool: &sqlx::SqlitePool) {
    let Ok(mut conn) = pool.acquire().await else { return };
    if !is_enabled(&mut conn).await {
        return;
    }
    let _ = write_setting(&mut conn, ENABLED_KEY, "false").await;
    let _ = sqlx::query("DELETE FROM sync_journal").execute(&mut *conn).await;
}

#[cfg(test)]
pub(crate) async fn enable_for_test(pool: &sqlx::SqlitePool) {
    let mut conn = pool.acquire().await.unwrap();
    write_setting(&mut conn, ENABLED_KEY, "true").await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn sync_is_off_by_default_and_asking_writes_nothing() {
        let pool = test_pool().await;
        let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_settings").fetch_one(&pool).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert!(!is_enabled(&mut conn).await);
        drop(conn);
        let after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_settings").fetch_one(&pool).await.unwrap();
        assert_eq!(before, after);
    }

    #[tokio::test]
    async fn only_the_exact_value_true_turns_it_on() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        for v in ["false", "1", "TRUE", "", "yes"] {
            write_setting(&mut conn, ENABLED_KEY, v).await.unwrap();
            assert!(!is_enabled(&mut conn).await, "{v:?}");
        }
        write_setting(&mut conn, ENABLED_KEY, "true").await.unwrap();
        assert!(is_enabled(&mut conn).await);
    }

    #[tokio::test]
    async fn the_device_id_is_random_created_lazily_and_stable() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(read_setting(&mut conn, DEVICE_ID_KEY).await.unwrap(), None);
        let a = device_id(&mut conn).await.unwrap();
        assert!(is_device_id(&a), "{a}");
        assert_eq!(device_id(&mut conn).await.unwrap(), a);
        // A damaged value is replaced rather than trusted.
        write_setting(&mut conn, DEVICE_ID_KEY, "not-an-id").await.unwrap();
        let b = device_id(&mut conn).await.unwrap();
        assert!(is_device_id(&b));
        // Another installation gets another id.
        let other = test_pool().await;
        let mut other_conn = other.acquire().await.unwrap();
        assert_ne!(device_id(&mut other_conn).await.unwrap(), b);
    }

    #[tokio::test]
    async fn stopping_after_an_account_is_deleted_keeps_local_data_and_clears_the_queue() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m', 'T', 'now', 'now')")
            .execute(&pool)
            .await
            .unwrap();
        enable_for_test(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        journal::record_upsert(&mut conn, journal::ObjectKind::Meeting, "m").await.unwrap();
        drop(conn);
        stop_after_account_deleted(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        assert!(!is_enabled(&mut conn).await);
        let journal: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sync_journal").fetch_one(&mut *conn).await.unwrap();
        let meetings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings").fetch_one(&mut *conn).await.unwrap();
        assert_eq!((journal, meetings), (0, 1));
    }
}
