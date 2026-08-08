use crate::database::models::DeviceCert;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct DeviceCertRepository;

impl DeviceCertRepository {
    /// Returns the locally cached device cert, if `enable_sync` (or a
    /// renewal) has ever succeeded. There is at most one row -- see the
    /// `device_cert` migration.
    pub async fn get(pool: &SqlitePool) -> Result<Option<DeviceCert>, SqlxError> {
        sqlx::query_as::<_, DeviceCert>("SELECT * FROM device_cert LIMIT 1")
            .fetch_optional(pool)
            .await
    }

    /// Replaces the cached cert with the given values. There is only ever
    /// one row in this table (one device, one cert) -- `enable_sync` and the
    /// renewal worker both call this to overwrite whatever was there before,
    /// which may be a different `device_id` than last time (design doc §5:
    /// vaerksted-auth mints its own `device.id` per successful `POST
    /// /devices` call, not something the client controls or reuses).
    pub async fn upsert(
        pool: &SqlitePool,
        device_id: &str,
        identity_id: &str,
        public_key: &str,
        expires_at: &str,
        signature: &str,
    ) -> Result<(), SqlxError> {
        let mut tx = pool.begin().await?;
        sqlx::query("DELETE FROM device_cert")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO device_cert (device_id, identity_id, public_key, expires_at, signature)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(device_id)
        .bind(identity_id)
        .bind(public_key)
        .bind(expires_at)
        .bind(signature)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;

        Ok(())
    }
}
