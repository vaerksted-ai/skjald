//! Ask: a question about one session (or all), answered with citations.
//!
//! Owned by the "intelligence" feature. The logic is `skjald_core::ask`.

use crate::outcome::{as_builtin, builtin_for};
use crate::{SkjaldCore, SkjaldError};

/// One transcript line the answer relies on. Everything but the id comes from the stored line,
/// never from the model.
#[derive(Debug, Clone, uniffi::Record)]
pub struct AskCitation {
    pub meeting_id: String,
    pub meeting_title: String,
    pub line_id: String,
    /// Seconds into the recording.
    pub t: f64,
    /// The stored (corrected) line text.
    pub text: String,
}

/// `found == false` carries a fixed "That isn't in ..." sentence and no citations.
#[derive(Debug, Clone, uniffi::Record)]
pub struct AskAnswer {
    pub found: bool,
    pub answer: String,
    pub citations: Vec<AskCitation>,
}

impl From<skjald_core::ask::AskAnswer> for AskAnswer {
    fn from(a: skjald_core::ask::AskAnswer) -> Self {
        AskAnswer {
            found: a.found,
            answer: a.answer,
            citations: a
                .citations
                .into_iter()
                .map(|c| AskCitation {
                    meeting_id: c.meeting_id,
                    meeting_title: c.meeting_title,
                    line_id: c.line_id,
                    t: c.t,
                    text: c.text,
                })
                .collect(),
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Answers `question` from one session (`meeting_id`) or, with `None`, from every session the
    /// person still keeps, with the model configured for outcomes. One non-streaming completion:
    /// seconds on a cloud model, up to a minute or more on a small on-device one. `language` is a
    /// BCP-47 code; `None` follows the session's summary language, else the question's.
    /// With a cloud provider the question and the selected lines leave the device.
    pub async fn ask(
        &self,
        meeting_id: Option<String>,
        question: String,
        language: Option<String>,
    ) -> Result<AskAnswer, SkjaldError> {
        let builtin = builtin_for(self);
        skjald_core::ask::ask(&self.pool, self.host.as_ref(), as_builtin(&builtin), meeting_id, question, language)
            .await
            .map(Into::into)
            .map_err(|message| SkjaldError::Failed { message })
    }

    /// The provider id configured for outcomes and Ask ("claude", "groq", "openrouter", "openai",
    /// "custom-openai", "ollama", "builtin-ai"), or `None` when none is set up. The Ask bar
    /// names a cloud provider in its disclosure from this.
    pub async fn outcome_model_provider(&self) -> Result<Option<String>, SkjaldError> {
        let cfg = skjald_core::llm::config::get_model_config(&self.pool)
            .await
            .map_err(SkjaldError::from_display)?;
        Ok(cfg.map(|c| c.provider))
    }
}
