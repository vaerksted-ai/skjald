pub mod commands;
pub mod correction;
pub mod suggest;

use log::{info, warn};
use sqlx::SqlitePool;

use crate::database::repositories::dictionary::DictionaryRepository;

/// How many top terms to fold into a whisper.cpp initial_prompt.
const MAX_PROMPT_TERMS: i64 = 50;

/// Builds a whisper.cpp initial_prompt from the shared dictionary's most frequent/recent
/// terms, or `None` if the dictionary is empty. Read by both the meeting transcription
/// path and the dictation path, but only the Whisper engine actually applies it - Parakeet
/// has no prompt/hotword mechanism, so it's a no-op there (a warning is logged instead of
/// silently dropping it).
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

/// Records a detected post-dictation correction (misheard -> corrected) into the shared
/// dictionary. Best-effort: errors are logged and swallowed rather than propagated, since
/// this is background enrichment and must never fail dictation itself.
pub async fn contribute_correction(pool: &SqlitePool, misheard: &str, corrected: &str, source: &str) {
    info!(
        "📖 dictionary: recording correction from {}: '{}' -> '{}'",
        source, misheard, corrected
    );
    if let Err(e) = DictionaryRepository::record_correction(pool, corrected, misheard, source).await {
        warn!("dictionary: failed to record correction from {}: {}", source, e);
    }
}
