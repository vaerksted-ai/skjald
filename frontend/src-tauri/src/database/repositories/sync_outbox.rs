//! Local outbound queue of field edits awaiting confirmation from
//! vaerksted-sync (vaerksted-auth-and-sync M4). See the `sync_outbox`
//! migration and `sync::engine::record_local_edit` / `sync::outbox_worker`.

use crate::database::models::SyncOutboxRow;
use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

pub struct SyncOutboxRepository;

impl SyncOutboxRepository {
    /// Enqueues one field edit. Called synchronously right after a local
    /// write succeeds -- never as part of that write's own transaction (see
    /// `sync::engine::record_local_edit`'s doc comment for why).
    pub async fn enqueue(
        pool: &SqlitePool,
        meeting_id: &str,
        field: &str,
        logical_clock: i64,
        payload: &str,
    ) -> Result<i64, SqlxError> {
        let now = Utc::now().to_rfc3339();
        let result = sqlx::query(
            "INSERT INTO sync_outbox (meeting_id, field, logical_clock, payload, created_at, pushed_at)
             VALUES (?, ?, ?, ?, ?, NULL)",
        )
        .bind(meeting_id)
        .bind(field)
        .bind(logical_clock)
        .bind(payload)
        .bind(&now)
        .execute(pool)
        .await?;

        Ok(result.last_insert_rowid())
    }

    /// Rows not yet confirmed pushed, oldest first -- `sync::outbox_worker`
    /// must push them to `/sync/push` in this order (design doc: "POSTs
    /// undelivered ... rows to /sync/push in order").
    pub async fn find_undelivered(
        pool: &SqlitePool,
        limit: i64,
    ) -> Result<Vec<SyncOutboxRow>, SqlxError> {
        sqlx::query_as::<_, SyncOutboxRow>(
            "SELECT * FROM sync_outbox WHERE pushed_at IS NULL ORDER BY id ASC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(pool)
        .await
    }

    /// Marks a row as successfully delivered. Rows are never deleted -- see
    /// the migration's doc comment on why this doubles as a local audit
    /// trail.
    pub async fn mark_pushed(pool: &SqlitePool, id: i64) -> Result<(), SqlxError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query("UPDATE sync_outbox SET pushed_at = ? WHERE id = ?")
            .bind(&now)
            .bind(id)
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
    async fn enqueue_and_find_undelivered_returns_rows_in_order() {
        let pool = test_pool().await;
        SyncOutboxRepository::enqueue(&pool, "m1", "title", 1, "A")
            .await
            .unwrap();
        SyncOutboxRepository::enqueue(&pool, "m1", "notes", 2, "B")
            .await
            .unwrap();

        let rows = SyncOutboxRepository::find_undelivered(&pool, 10)
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].field, "title");
        assert_eq!(rows[1].field, "notes");
        assert!(rows.iter().all(|r| r.pushed_at.is_none()));
    }

    #[tokio::test]
    async fn mark_pushed_excludes_row_from_future_undelivered_lookups() {
        let pool = test_pool().await;
        let id = SyncOutboxRepository::enqueue(&pool, "m1", "title", 1, "A")
            .await
            .unwrap();

        SyncOutboxRepository::mark_pushed(&pool, id).await.unwrap();

        let rows = SyncOutboxRepository::find_undelivered(&pool, 10)
            .await
            .unwrap();
        assert!(rows.is_empty());
    }
}
