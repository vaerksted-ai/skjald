//! Home: search across sessions. Owned by the "home" feature.

use crate::{SkjaldCore, SkjaldError};

/// One matching transcript line (corrections applied) in a session.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Moment {
    pub meeting_id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    pub line_id: String,
    /// Seconds into the recording.
    pub t: Option<f64>,
    pub text: String,
    pub speaker: Option<String>,
    pub tag: Option<String>,
}

impl From<skjald_core::home::Moment> for Moment {
    fn from(m: skjald_core::home::Moment) -> Self {
        Moment {
            meeting_id: m.meeting_id,
            title: m.title,
            started_at: m.started_at,
            line_id: m.line_id,
            t: m.t,
            text: m.text,
            speaker: m.speaker,
            tag: m.tag,
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Word search over every session's transcript, newest session first, at most 100 lines.
    /// Case-insensitive, on the corrected text. An empty query returns nothing. `tag` keeps the
    /// sessions with that tag (any casing); `from` / `to` (RFC3339) bound the session's start,
    /// `from` inclusive and `to` exclusive. The speaker filter stays out until a screen needs it.
    pub async fn search_moments(
        &self,
        query: String,
        tag: Option<String>,
        from: Option<String>,
        to: Option<String>,
    ) -> Result<Vec<Moment>, SkjaldError> {
        skjald_core::home::search_moments(&self.pool, &query, None, tag.as_deref(), from.as_deref(), to.as_deref(), 100)
            .await
            .map(|rows| rows.into_iter().map(Into::into).collect())
            .map_err(SkjaldError::from_display)
    }
}
