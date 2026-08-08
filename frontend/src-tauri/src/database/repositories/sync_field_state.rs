//! Per-`(meeting_id, field)` last-write-wins state (vaerksted-auth-and-sync
//! M4, design doc §9). See `sync::engine` for the comparison logic that
//! decides *when* to call `set` below -- this repository is pure storage.

use crate::database::models::SyncFieldState;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct SyncFieldStateRepository;

impl SyncFieldStateRepository {
    pub async fn get(
        pool: &SqlitePool,
        meeting_id: &str,
        field: &str,
    ) -> Result<Option<SyncFieldState>, SqlxError> {
        sqlx::query_as::<_, SyncFieldState>(
            "SELECT * FROM sync_field_state WHERE meeting_id = ? AND field = ?",
        )
        .bind(meeting_id)
        .bind(field)
        .fetch_optional(pool)
        .await
    }

    /// Unconditional upsert -- callers (both the local-edit path, where a
    /// local write always wins immediately, and the incoming-blob path,
    /// after `sync::engine::should_apply_incoming` has already said yes)
    /// have already decided this write should win.
    pub async fn set(
        pool: &SqlitePool,
        meeting_id: &str,
        field: &str,
        device_id: &str,
        logical_clock: i64,
    ) -> Result<(), SqlxError> {
        sqlx::query(
            "INSERT INTO sync_field_state (meeting_id, field, device_id, logical_clock)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(meeting_id, field) DO UPDATE SET
                device_id = excluded.device_id,
                logical_clock = excluded.logical_clock",
        )
        .bind(meeting_id)
        .bind(field)
        .bind(device_id)
        .bind(logical_clock)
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
    async fn get_returns_none_when_no_row_exists() {
        let pool = test_pool().await;
        let state = SyncFieldStateRepository::get(&pool, "m1", "title")
            .await
            .unwrap();
        assert!(state.is_none());
    }

    #[tokio::test]
    async fn set_then_get_round_trips() {
        let pool = test_pool().await;
        SyncFieldStateRepository::set(&pool, "m1", "title", "dev-a", 3)
            .await
            .unwrap();

        let state = SyncFieldStateRepository::get(&pool, "m1", "title")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.device_id, "dev-a");
        assert_eq!(state.logical_clock, 3);
    }

    #[tokio::test]
    async fn set_overwrites_existing_row_for_same_meeting_and_field() {
        let pool = test_pool().await;
        SyncFieldStateRepository::set(&pool, "m1", "title", "dev-a", 3)
            .await
            .unwrap();
        SyncFieldStateRepository::set(&pool, "m1", "title", "dev-b", 5)
            .await
            .unwrap();

        let state = SyncFieldStateRepository::get(&pool, "m1", "title")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(state.device_id, "dev-b");
        assert_eq!(state.logical_clock, 5);
    }

    #[tokio::test]
    async fn different_fields_on_the_same_meeting_are_independent() {
        let pool = test_pool().await;
        SyncFieldStateRepository::set(&pool, "m1", "title", "dev-a", 1)
            .await
            .unwrap();
        SyncFieldStateRepository::set(&pool, "m1", "notes", "dev-a", 1)
            .await
            .unwrap();

        assert!(SyncFieldStateRepository::get(&pool, "m1", "title")
            .await
            .unwrap()
            .is_some());
        assert!(SyncFieldStateRepository::get(&pool, "m1", "notes")
            .await
            .unwrap()
            .is_some());
    }
}
