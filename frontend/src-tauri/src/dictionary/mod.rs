pub mod extraction;

use log::{info, warn};
use sqlx::SqlitePool;

use crate::database::repositories::dictionary::DictionaryRepository;

/// How many top terms to fold into a whisper.cpp initial_prompt.
const MAX_PROMPT_TERMS: i64 = 50;

/// Builds a whisper.cpp initial_prompt from the shared dictionary's most frequent/recent
/// terms, or `None` if the dictionary is empty. Read by both the meeting transcription
/// path and the dictation path.
// TEMP DEBUG LOGGING: remove the info!() calls below once manual testing of the shared
// dictionary (Phase 4) is done.
pub async fn build_initial_prompt(pool: &SqlitePool) -> Option<String> {
    match DictionaryRepository::top_terms(pool, MAX_PROMPT_TERMS).await {
        Ok(terms) if !terms.is_empty() => {
            info!("📖 dictionary: built initial_prompt with {} term(s): {}", terms.len(), terms.join(", "));
            Some(terms.join(", "))
        }
        Ok(_) => {
            info!("📖 dictionary: no terms yet, initial_prompt is empty");
            None
        }
        Err(e) => {
            warn!("dictionary: failed to build initial prompt: {}", e);
            None
        }
    }
}

/// Extracts candidate vocabulary terms from `text` and upserts them into the shared
/// dictionary. Best-effort: errors are logged and swallowed rather than propagated, since
/// this is background enrichment and must never fail a transcription or a summary save.
pub async fn contribute_terms(pool: &SqlitePool, text: &str, source: &str) {
    let terms = extraction::extract_candidate_terms(text);
    if terms.is_empty() {
        info!("📖 dictionary: no candidate terms extracted from {} text", source);
        return;
    }

    info!("📖 dictionary: contributing {} term(s) from {}: {:?}", terms.len(), source, terms);
    if let Err(e) = DictionaryRepository::upsert_terms(pool, &terms, source).await {
        warn!("dictionary: failed to upsert terms from {}: {}", source, e);
    }
}
