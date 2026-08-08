//! Single-row sync cursor (vaerksted-auth-and-sync M4, design doc §9): this
//! device's own monotonic `local_logical_clock`, and `last_server_seq`, the
//! high-water mark for `GET /sync/pull?since=`. See the `sync_watermark`
//! migration for why these are two distinct counters in two distinct id
//! spaces.

use crate::database::models::SyncWatermark;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct SyncWatermarkRepository;

impl SyncWatermarkRepository {
    /// Creates the single row (id = 1, both counters at 0) if it doesn't
    /// exist yet. Idempotent -- safe to call before every operation below.
    async fn ensure_row(pool: &SqlitePool) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT OR IGNORE INTO sync_watermark (id, last_server_seq, local_logical_clock)
             VALUES (1, 0, 0)",
        )
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn get(pool: &SqlitePool) -> Result<SyncWatermark, SqlxError> {
        Self::ensure_row(pool).await?;
        sqlx::query_as::<_, SyncWatermark>("SELECT * FROM sync_watermark WHERE id = 1")
            .fetch_one(pool)
            .await
    }

    /// Atomically increments and returns this device's own logical clock --
    /// the "simple incrementing integer stored locally" the design doc calls
    /// for, not derived from a timestamp. Every local field edit (on any
    /// meeting, any field) advances the same counter.
    pub async fn increment_local_logical_clock(pool: &SqlitePool) -> Result<i64, SqlxError> {
        Self::ensure_row(pool).await?;
        let (clock,): (i64,) = sqlx::query_as(
            "UPDATE sync_watermark SET local_logical_clock = local_logical_clock + 1
             WHERE id = 1 RETURNING local_logical_clock",
        )
        .fetch_one(pool)
        .await?;
        Ok(clock)
    }

    /// Advances the pull/WS watermark. Callers pass the highest `server_seq`
    /// they've now consumed; this only ever moves forward (a stale/duplicate
    /// message re-applying an old `server_seq` must not rewind the
    /// watermark, e.g. if pull catch-up and the first live WS messages
    /// overlap).
    pub async fn advance_last_server_seq(pool: &SqlitePool, server_seq: i64) -> Result<(), SqlxError> {
        Self::ensure_row(pool).await?;
        sqlx::query(
            "UPDATE sync_watermark SET last_server_seq = MAX(last_server_seq, ?) WHERE id = 1",
        )
        .bind(server_seq)
        .execute(pool)
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn get_creates_the_row_on_first_call_with_zeroed_counters() {
        let pool = test_pool().await;
        let watermark = SyncWatermarkRepository::get(&pool).await.unwrap();
        assert_eq!(watermark.last_server_seq, 0);
        assert_eq!(watermark.local_logical_clock, 0);
    }

    #[tokio::test]
    async fn increment_local_logical_clock_is_monotonic() {
        let pool = test_pool().await;
        let first = SyncWatermarkRepository::increment_local_logical_clock(&pool)
            .await
            .unwrap();
        let second = SyncWatermarkRepository::increment_local_logical_clock(&pool)
            .await
            .unwrap();
        assert_eq!(first, 1);
        assert_eq!(second, 2);
    }

    #[tokio::test]
    async fn advance_last_server_seq_never_moves_backward() {
        let pool = test_pool().await;
        SyncWatermarkRepository::advance_last_server_seq(&pool, 10)
            .await
            .unwrap();
        SyncWatermarkRepository::advance_last_server_seq(&pool, 3)
            .await
            .unwrap();

        let watermark = SyncWatermarkRepository::get(&pool).await.unwrap();
        assert_eq!(watermark.last_server_seq, 10);
    }
}
