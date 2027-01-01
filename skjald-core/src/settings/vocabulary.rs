//! Words it should know: the vocabulary of names and product words the transcriber is told about.
//! Listed, added, renamed and removed from Settings > Language (the same rules as the Tauri app's
//! `DictionaryRepository`, which also records corrections).

use chrono::Utc;
use serde::Serialize;
use sqlx::SqlitePool;
use uuid::Uuid;

pub const MAX_TERM_CHARS: usize = 80;

#[derive(Debug, Clone, Serialize, PartialEq, sqlx::FromRow)]
pub struct VocabularyTerm {
    pub id: String,
    pub term: String,
    pub source: String,
    pub frequency: i64,
    /// What the engine wrote instead, when a correction taught it this word.
    pub misheard: Option<String>,
    /// How often the person corrected this word (0 for a word added by hand and never corrected).
    pub corrected: i64,
}

const COLUMNS: &str =
    "id, term, source, frequency, misheard, CASE WHEN misheard IS NULL THEN 0 ELSE frequency END AS corrected";

pub async fn list_terms(pool: &SqlitePool) -> Result<Vec<VocabularyTerm>, String> {
    sqlx::query_as::<_, VocabularyTerm>(&format!(
        "SELECT {COLUMNS} FROM dictionary ORDER BY corrected DESC, last_seen DESC"
    ))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

/// Adds a word or name by hand. Trims it, refuses an empty or over-long one (80 characters), and
/// returns the existing entry when the word is already there in any casing.
pub async fn add_term(pool: &SqlitePool, term: &str) -> Result<VocabularyTerm, String> {
    let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
    if term.is_empty() {
        return Err("Type a word or name to add".to_string());
    }
    if term.chars().count() > MAX_TERM_CHARS {
        return Err(format!("A vocabulary entry can be at most {MAX_TERM_CHARS} characters"));
    }
    let db = |e: sqlx::Error| format!("Failed to add the word: {e}");

    // SQLite's NOCASE only folds ASCII, so "Ørsted" and "ørsted" are compared here.
    let wanted = term.to_lowercase();
    if let Some(existing) = list_terms(pool).await?.into_iter().find(|e| e.term.to_lowercase() == wanted) {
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
    match inserted {
        Ok(_) => sqlx::query_as::<_, VocabularyTerm>(&format!("SELECT {COLUMNS} FROM dictionary WHERE id = ?"))
            .bind(&id)
            .fetch_one(pool)
            .await
            .map_err(db),
        // Lost a race with the same term: return that one.
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            sqlx::query_as::<_, VocabularyTerm>(&format!("SELECT {COLUMNS} FROM dictionary WHERE term = ?"))
                .bind(&term)
                .fetch_one(pool)
                .await
                .map_err(db)
        }
        Err(e) => Err(db(e)),
    }
}

pub async fn rename_term(pool: &SqlitePool, id: &str, new_term: &str) -> Result<(), String> {
    sqlx::query("UPDATE dictionary SET term = ? WHERE id = ?")
        .bind(new_term)
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn remove_term(pool: &SqlitePool, id: &str) -> Result<(), String> {
    sqlx::query("DELETE FROM dictionary WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn a_new_term_is_trimmed_and_stored_as_manual() {
        let pool = test_pool().await;
        let entry = add_term(&pool, "  Bergman \n  & Co ").await.unwrap();
        assert_eq!(entry.term, "Bergman & Co");
        assert_eq!((entry.source.as_str(), entry.frequency, entry.misheard), ("manual", 1, None));
        assert_eq!(entry.corrected, 0);
        assert_eq!(list_terms(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn empty_and_too_long_terms_are_refused_and_the_limit_counts_characters() {
        let pool = test_pool().await;
        assert!(add_term(&pool, "   ").await.is_err());
        assert!(add_term(&pool, &"x".repeat(MAX_TERM_CHARS + 1)).await.is_err());
        assert!(add_term(&pool, &"ø".repeat(MAX_TERM_CHARS)).await.is_ok());
        assert_eq!(list_terms(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_term_already_there_comes_back_in_any_casing() {
        let pool = test_pool().await;
        let first = add_term(&pool, "Skjald").await.unwrap();
        let again = add_term(&pool, "  skjald ").await.unwrap();
        assert_eq!(again.id, first.id);
        let a = add_term(&pool, "Ørsted").await.unwrap();
        let b = add_term(&pool, "ørsted").await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(list_terms(&pool).await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_term_is_renamed_and_removed() {
        let pool = test_pool().await;
        let e = add_term(&pool, "Bergmann").await.unwrap();
        rename_term(&pool, &e.id, "Bergman").await.unwrap();
        assert_eq!(list_terms(&pool).await.unwrap()[0].term, "Bergman");
        remove_term(&pool, &e.id).await.unwrap();
        assert!(list_terms(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn each_word_says_how_often_it_was_corrected() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        add_term(&pool, "Skjald").await.unwrap();
        add_term(&pool, "Hjørring").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Hjørring", "jørring", "correction").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Ørsted", "ersted", "correction").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Ørsted", "ersted", "correction").await.unwrap();
        let counts: Vec<(String, i64)> = list_terms(&pool).await.unwrap().into_iter().map(|t| (t.term, t.corrected)).collect();
        assert_eq!(counts, vec![("Ørsted".to_string(), 2), ("Hjørring".to_string(), 1), ("Skjald".to_string(), 0)]);
    }
}
