use crate::database::models::DeviceIdentity;
use chrono::{DateTime, Utc};
use sqlx::{Error as SqlxError, SqlitePool};

pub struct IdentityRepository;

impl IdentityRepository {
    /// Returns this device's identity row, if `create` has already run.
    /// There is exactly one row in `device_identity` per install (see the
    /// vaerksted-auth-and-sync M1 design doc, §5/§6) -- `get_device_identity`
    /// treats "no row" as "keypair not generated yet" and calls `create` to
    /// backfill it.
    pub async fn get(pool: &SqlitePool) -> Result<Option<DeviceIdentity>, SqlxError> {
        sqlx::query_as::<_, DeviceIdentity>("SELECT * FROM device_identity LIMIT 1")
            .fetch_optional(pool)
            .await
    }

    /// Inserts this device's identity row. Only the device's *public* key is
    /// ever written here -- the private key lives exclusively in the OS
    /// keychain (see `identity::keypair::load_or_generate_signing_key`) and
    /// must never reach this repository.
    pub async fn create(
        pool: &SqlitePool,
        device_id: &str,
        public_key: &str,
        platform: &str,
        created_at: DateTime<Utc>,
    ) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO device_identity (device_id, public_key, platform, created_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(device_id)
        .bind(public_key)
        .bind(platform)
        .bind(created_at)
        .execute(pool)
        .await?;

        Ok(())
    }
}
