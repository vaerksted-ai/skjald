use chrono::Utc;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::database::models::DictionaryEntry;

pub struct DictionaryRepository;

impl DictionaryRepository {
    /// Records a single detected correction (misheard -> corrected): creates a new row or
    /// bumps the frequency/last_seen/source/misheard of the existing one (matched
    /// case-insensitively via the `term` column's `COLLATE NOCASE` constraint).
    pub async fn record_correction(
        pool: &SqlitePool,
        corrected: &str,
        misheard: &str,
        source: &str,
    ) -> Result<(), sqlx::Error> {
        let now = Utc::now();

        sqlx::query(
            "INSERT INTO dictionary (id, term, source, frequency, first_seen, last_seen, misheard)
             VALUES (?, ?, ?, 1, ?, ?, ?)
             ON CONFLICT(term) DO UPDATE SET
                 frequency = frequency + 1,
                 last_seen = excluded.last_seen,
                 source = excluded.source,
                 misheard = excluded.misheard",
        )
        .bind(format!("dict-{}", Uuid::new_v4()))
        .bind(corrected)
        .bind(source)
        .bind(now)
        .bind(now)
        .bind(misheard)
        .execute(pool)
        .await?;

        Ok(())
    }

    /// Returns the top terms by frequency (then recency), for use as a whisper.cpp
    /// initial_prompt.
    pub async fn top_terms(pool: &SqlitePool, limit: i64) -> Result<Vec<String>, sqlx::Error> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT term FROM dictionary ORDER BY frequency DESC, last_seen DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(pool)
        .await?;

        Ok(rows.into_iter().map(|(term,)| term).collect())
    }

    /// Returns every learned term, most frequent (then most recent) first - for the
    /// dictionary management page.
    pub async fn list_all(pool: &SqlitePool) -> Result<Vec<DictionaryEntry>, sqlx::Error> {
        sqlx::query_as::<_, DictionaryEntry>(
            "SELECT * FROM dictionary ORDER BY frequency DESC, last_seen DESC",
        )
        .fetch_all(pool)
        .await
    }

    /// Renames a learned term (e.g. the user fixing a bad auto-detected correction).
    pub async fn update_term(pool: &SqlitePool, id: &str, new_term: &str) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE dictionary SET term = ? WHERE id = ?")
            .bind(new_term)
            .bind(id)
            .execute(pool)
            .await?;

        Ok(())
    }

    /// Deletes a learned term outright.
    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM dictionary WHERE id = ?")
            .bind(id)
            .execute(pool)
            .await?;

        Ok(())
    }
}
