use sqlx::SqlitePool;

use crate::database::models::DictationEntry;

pub struct DictationRepository;

impl DictationRepository {
    /// Persists a single finished dictation capture.
    pub async fn insert(
        pool: &SqlitePool,
        id: &str,
        text: &str,
        created_at: &str,
        duration_ms: Option<i64>,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT INTO dictations (id, text, created_at, duration_ms) VALUES (?, ?, ?, ?)",
        )
        .bind(id)
        .bind(text)
        .bind(created_at)
        .bind(duration_ms)
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Returns every dictation, newest first, for the unified transcripts page.
    pub async fn list_all(pool: &SqlitePool) -> Result<Vec<DictationEntry>, sqlx::Error> {
        let rows = sqlx::query_as::<_, DictationEntry>(
            "SELECT id, text, created_at, duration_ms FROM dictations ORDER BY created_at DESC",
        )
        .fetch_all(pool)
        .await?;

        Ok(rows)
    }

    /// Deletes a single dictation by id. Returns whether a row was actually removed.
    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query("DELETE FROM dictations WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;

        Ok(result.rows_affected() > 0)
    }
}
