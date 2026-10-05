//! Quotes: lines saved from a transcript, shown on the session page.
//!
//! Thin wrappers over `skjald_core::database::repositories::quote`.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::database::models::Quote;
use skjald_core::database::repositories::quote::{NewQuote, QuotesRepository};

/// A saved quote. `text` and `speaker_name` are snapshots taken when it was saved.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SessionQuote {
    pub id: String,
    pub meeting_id: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub speaker_name: Option<String>,
    pub text: String,
    /// RFC3339.
    pub created_at: String,
}

impl From<Quote> for SessionQuote {
    fn from(q: Quote) -> Self {
        SessionQuote {
            id: q.id,
            meeting_id: q.meeting_id,
            start_seconds: q.start_seconds,
            end_seconds: q.end_seconds,
            speaker_name: q.speaker_name,
            text: q.text,
            created_at: q.created_at.to_rfc3339(),
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Saves a line as a quote. `line_id` is the transcript line it starts at; `text` is what to keep
    /// (the corrected text the person sees).
    pub async fn quote_save(
        &self,
        meeting_id: String,
        line_id: Option<String>,
        start_seconds: f64,
        end_seconds: f64,
        speaker_name: Option<String>,
        text: String,
    ) -> Result<SessionQuote, SkjaldError> {
        QuotesRepository::create(
            &self.pool,
            NewQuote { meeting_id, line_id, start_seconds, end_seconds, speaker_name, text },
        )
        .await
        .map(Into::into)
        .map_err(SkjaldError::from_display)
    }

    /// One session's quotes, in the order they were said.
    pub async fn quote_list(&self, meeting_id: String) -> Result<Vec<SessionQuote>, SkjaldError> {
        QuotesRepository::list_for_meeting(&self.pool, &meeting_id)
            .await
            .map(|list| list.into_iter().map(Into::into).collect())
            .map_err(SkjaldError::from_display)
    }

    /// Removes one quote. `false` when there was none.
    pub async fn quote_delete(&self, id: String) -> Result<bool, SkjaldError> {
        QuotesRepository::delete(&self.pool, &id).await.map_err(SkjaldError::from_display)
    }
}
