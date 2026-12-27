use chrono::Utc;
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::database::models::DictionaryEntry;
use crate::dictionary::SavedWord;

pub struct DictionaryRepository;

/// The longest term that can be added by hand, in characters.
pub const MAX_TERM_CHARS: usize = 80;

#[derive(Debug, thiserror::Error)]
pub enum CreateTermError {
    #[error("Type a word or name to add")]
    Empty,
    #[error("A vocabulary entry can be at most {MAX_TERM_CHARS} characters")]
    TooLong,
    #[error("Failed to add the word: {0}")]
    Database(#[from] sqlx::Error),
}

impl DictionaryRepository {
    /// Records a single detected correction (misheard -> corrected): creates a new row or
    /// bumps the frequency/last_seen/source/misheard of the existing one (matched
    /// case-insensitively via the `term` column's `COLLATE NOCASE` constraint).
    ///
    /// `frequency` is the number of corrections. A word added by hand starts at 1 with no `misheard`
    /// (never corrected), so its first correction keeps the 1 instead of adding to it.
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
                 frequency = CASE WHEN misheard IS NULL THEN frequency ELSE frequency + 1 END,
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

    /// Adds a word or name by hand. The term is trimmed (inner runs of whitespace become one
    /// space); empty and over-long terms are refused. A term that is already there - in any
    /// casing, accents and all - is returned as it stands rather than added twice.
    pub async fn create_term(pool: &SqlitePool, term: &str) -> Result<DictionaryEntry, CreateTermError> {
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        if term.is_empty() {
            return Err(CreateTermError::Empty);
        }
        if term.chars().count() > MAX_TERM_CHARS {
            return Err(CreateTermError::TooLong);
        }

        // SQLite's NOCASE only folds ASCII, so "Ørsted" and "ørsted" are compared here.
        let wanted = term.to_lowercase();
        if let Some(existing) = Self::list_all(pool)
            .await?
            .into_iter()
            .find(|e| e.term.to_lowercase() == wanted)
        {
            return Ok(existing);
        }

        let now = Utc::now();
        let id = format!("dict-{}", Uuid::new_v4());
        let inserted = sqlx::query(
            "INSERT INTO dictionary (id, term, source, frequency, first_seen, last_seen, misheard)
             VALUES (?, ?, 'manual', 1, ?, ?, NULL)",
        )
        .bind(&id)
        .bind(&term)
        .bind(now)
        .bind(now)
        .execute(pool)
        .await;
        let entry = match inserted {
            Ok(_) => sqlx::query_as::<_, DictionaryEntry>("SELECT * FROM dictionary WHERE id = ?")
                .bind(&id)
                .fetch_one(pool)
                .await?,
            // Lost a race with the same term: return that one.
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                sqlx::query_as::<_, DictionaryEntry>("SELECT * FROM dictionary WHERE term = ?")
                    .bind(&term)
                    .fetch_one(pool)
                    .await?
            }
            Err(e) => return Err(e.into()),
        };
        Ok(entry)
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

    /// Every saved word with how often it was corrected (0 for a word added by hand and never
    /// corrected), the most corrected first and, among equals, the most recently used first.
    pub async fn words_by_corrections(pool: &SqlitePool) -> Result<Vec<SavedWord>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT term, CASE WHEN misheard IS NULL THEN 0 ELSE frequency END AS corrected
             FROM dictionary ORDER BY corrected DESC, last_seen DESC",
        )
        .fetch_all(pool)
        .await?;

        Ok(rows.into_iter().map(|(term, corrected)| SavedWord { term, corrected }).collect())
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn a_new_term_is_trimmed_and_stored_as_manual() {
        let pool = test_pool().await;
        let entry = DictionaryRepository::create_term(&pool, "  Bergman 
  & Co ").await.unwrap();
        assert_eq!(entry.term, "Bergman & Co");
        assert_eq!(entry.source, "manual");
        assert_eq!(entry.frequency, 1);
        assert_eq!(entry.misheard, None);
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn empty_and_too_long_terms_are_refused() {
        let pool = test_pool().await;
        assert!(matches!(DictionaryRepository::create_term(&pool, "   ").await, Err(CreateTermError::Empty)));
        assert!(matches!(DictionaryRepository::create_term(&pool, "").await, Err(CreateTermError::Empty)));
        let long = "x".repeat(MAX_TERM_CHARS + 1);
        assert!(matches!(DictionaryRepository::create_term(&pool, &long).await, Err(CreateTermError::TooLong)));
        // The limit counts characters, not bytes.
        let exactly = "ø".repeat(MAX_TERM_CHARS);
        assert!(DictionaryRepository::create_term(&pool, &exactly).await.is_ok());
        assert!(DictionaryRepository::list_all(&pool).await.unwrap().len() == 1);
    }

    #[tokio::test]
    async fn a_term_already_there_comes_back_in_any_casing() {
        let pool = test_pool().await;
        let first = DictionaryRepository::create_term(&pool, "Skjald").await.unwrap();
        let again = DictionaryRepository::create_term(&pool, "  skjald ").await.unwrap();
        assert_eq!(again.id, first.id);
        assert_eq!(again.term, "Skjald");
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap().len(), 1);

        // Beyond ASCII too (SQLite's NOCASE would miss this one).
        let a = DictionaryRepository::create_term(&pool, "Ørsted").await.unwrap();
        let b = DictionaryRepository::create_term(&pool, "ørsted").await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_learned_term_is_returned_rather_than_duplicated() {
        let pool = test_pool().await;
        DictionaryRepository::record_correction(&pool, "Claude", "cloud", "correction").await.unwrap();
        let entry = DictionaryRepository::create_term(&pool, "claude").await.unwrap();
        assert_eq!(entry.source, "correction");
        assert_eq!(entry.misheard.as_deref(), Some("cloud"));
        assert_eq!(DictionaryRepository::list_all(&pool).await.unwrap().len(), 1);
    }
}
