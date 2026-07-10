use chrono::Utc;
use sqlx::SqlitePool;
use uuid::Uuid;

pub struct DictionaryRepository;

impl DictionaryRepository {
    /// Upserts a batch of terms in a single transaction. Each term either creates a new
    /// row or bumps the frequency/last_seen/source of the existing one (matched
    /// case-insensitively via the `term` column's `COLLATE NOCASE` constraint) - this is
    /// the merge point between meeting- and dictation-contributed vocabulary.
    pub async fn upsert_terms(
        pool: &SqlitePool,
        terms: &[String],
        source: &str,
    ) -> Result<(), sqlx::Error> {
        if terms.is_empty() {
            return Ok(());
        }

        let mut transaction = pool.begin().await?;
        let now = Utc::now();

        for term in terms {
            sqlx::query(
                "INSERT INTO dictionary (id, term, source, frequency, first_seen, last_seen)
                 VALUES (?, ?, ?, 1, ?, ?)
                 ON CONFLICT(term) DO UPDATE SET
                     frequency = frequency + 1,
                     last_seen = excluded.last_seen,
                     source = excluded.source",
            )
            .bind(format!("dict-{}", Uuid::new_v4()))
            .bind(term)
            .bind(source)
            .bind(now)
            .bind(now)
            .execute(&mut *transaction)
            .await?;
        }

        transaction.commit().await?;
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
}
