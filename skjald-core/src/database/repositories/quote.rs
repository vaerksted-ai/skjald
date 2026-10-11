use crate::database::models::Quote;
use crate::sync::journal::{self, ObjectKind};
use chrono::Utc;
use sqlx::{Error as SqlxError, SqlitePool};

/// Quotes saved from a session's transcript. `text` and `speaker_name` are
/// snapshots (see the migration), so reading one never joins back to the
/// transcript.
pub struct QuotesRepository;

#[derive(Debug, thiserror::Error)]
pub enum QuoteError {
    #[error("A quote needs some text")]
    Empty,
    #[error("A quote cannot end before it starts")]
    BadRange,
    #[error(transparent)]
    Db(#[from] SqlxError),
}

/// What the caller supplies when saving a quote.
#[derive(Debug, Clone)]
pub struct NewQuote {
    pub meeting_id: String,
    pub line_id: Option<String>,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub speaker_name: Option<String>,
    pub text: String,
}

impl QuotesRepository {
    pub async fn create(pool: &SqlitePool, new: NewQuote) -> Result<Quote, QuoteError> {
        let text = new.text.trim().to_string();
        if text.is_empty() {
            return Err(QuoteError::Empty);
        }
        if new.end_seconds < new.start_seconds {
            return Err(QuoteError::BadRange);
        }
        let id = format!("quote-{}", uuid::Uuid::new_v4());
        let mut tx = pool.begin().await?;
        sqlx::query(
            "INSERT INTO quotes (id, meeting_id, line_id, start_seconds, end_seconds, \
             speaker_name, text, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&id)
        .bind(&new.meeting_id)
        .bind(&new.line_id)
        .bind(new.start_seconds)
        .bind(new.end_seconds)
        .bind(&new.speaker_name)
        .bind(&text)
        .bind(Utc::now())
        .execute(&mut *tx)
        .await?;
        // Dormant: records nothing unless sync is on.
        journal::record_upsert(&mut tx, ObjectKind::Quotes, &journal::ids::quote(&new.meeting_id, &id)).await?;
        tx.commit().await?;
        Ok(sqlx::query_as::<_, Quote>("SELECT * FROM quotes WHERE id = ?")
            .bind(&id)
            .fetch_one(pool)
            .await?)
    }

    /// One session's quotes, in the order they were said.
    pub async fn list_for_meeting(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Result<Vec<Quote>, SqlxError> {
        sqlx::query_as::<_, Quote>(
            "SELECT * FROM quotes WHERE meeting_id = ? ORDER BY start_seconds ASC, created_at ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
    }

    pub async fn delete(pool: &SqlitePool, id: &str) -> Result<bool, SqlxError> {
        let mut tx = pool.begin().await?;
        let meeting_id: Option<String> = sqlx::query_scalar("SELECT meeting_id FROM quotes WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        let result = sqlx::query("DELETE FROM quotes WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        if let Some(meeting_id) = meeting_id.filter(|_| result.rows_affected() > 0) {
            journal::record_delete(&mut tx, ObjectKind::Quotes, &journal::ids::quote(&meeting_id, id)).await?;
        }
        tx.commit().await?;
        Ok(result.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    async fn meeting(pool: &SqlitePool, id: &str) {
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, 'Interview', ?, ?)",
        )
        .bind(id)
        .bind(Utc::now())
        .bind(Utc::now())
        .execute(pool)
        .await
        .expect("insert meeting");
    }

    fn new_quote(meeting_id: &str, start: f64, text: &str) -> NewQuote {
        NewQuote {
            meeting_id: meeting_id.to_string(),
            line_id: None,
            start_seconds: start,
            end_seconds: start + 4.0,
            speaker_name: Some("Maja".to_string()),
            text: text.to_string(),
        }
    }

    #[tokio::test]
    async fn saves_a_trimmed_snapshot() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        let saved = QuotesRepository::create(&pool, new_quote("m1", 12.0, "  I never find the export button.  "))
            .await
            .unwrap();
        assert_eq!(saved.text, "I never find the export button.");
        assert_eq!(saved.speaker_name.as_deref(), Some("Maja"));
    }

    #[tokio::test]
    async fn rejects_empty_text_and_backwards_range() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        assert!(matches!(
            QuotesRepository::create(&pool, new_quote("m1", 1.0, "   ")).await,
            Err(QuoteError::Empty)
        ));
        let mut backwards = new_quote("m1", 10.0, "text");
        backwards.end_seconds = 5.0;
        assert!(matches!(
            QuotesRepository::create(&pool, backwards).await,
            Err(QuoteError::BadRange)
        ));
    }

    #[tokio::test]
    async fn lists_one_session_in_spoken_order() {
        let pool = test_pool().await;
        meeting(&pool, "m1").await;
        meeting(&pool, "m2").await;
        QuotesRepository::create(&pool, new_quote("m1", 30.0, "later")).await.unwrap();
        QuotesRepository::create(&pool, new_quote("m1", 5.0, "earlier")).await.unwrap();
        QuotesRepository::create(&pool, new_quote("m2", 1.0, "other session")).await.unwrap();
        let m1 = QuotesRepository::list_for_meeting(&pool, "m1").await.unwrap();
        assert_eq!(m1.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["earlier", "later"]);
    }

    #[tokio::test]
    async fn delete_removes_a_quote_and_deleting_the_meeting_removes_the_rest() {
        let pool = test_pool().await;
        sqlx::query("PRAGMA foreign_keys = ON").execute(&pool).await.unwrap();
        meeting(&pool, "m1").await;
        let a = QuotesRepository::create(&pool, new_quote("m1", 1.0, "a")).await.unwrap();
        QuotesRepository::create(&pool, new_quote("m1", 2.0, "b")).await.unwrap();
        assert!(QuotesRepository::delete(&pool, &a.id).await.unwrap());
        assert!(!QuotesRepository::delete(&pool, &a.id).await.unwrap());
        sqlx::query("DELETE FROM meetings WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert!(QuotesRepository::list_for_meeting(&pool, "m1").await.unwrap().is_empty());
    }
}
