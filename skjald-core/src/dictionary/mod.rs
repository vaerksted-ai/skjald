pub mod correction;
pub mod suggest;

use log::{info, warn};
use sqlx::SqlitePool;

use crate::database::repositories::dictionary::DictionaryRepository;

/// How many top terms to fold into a whisper.cpp initial_prompt.
const MAX_PROMPT_TERMS: i64 = 50;

/// The saved words that go into a Whisper prompt: the same top terms, in the same order and with the
/// same cap as [`build_initial_prompt`]. Empty when there are none or the read fails.
pub async fn prompt_terms(pool: &SqlitePool) -> Vec<String> {
    match DictionaryRepository::top_terms(pool, MAX_PROMPT_TERMS).await {
        Ok(terms) => terms,
        Err(e) => {
            warn!("dictionary: failed to read prompt terms: {}", e);
            Vec::new()
        }
    }
}

/// The text handed to Whisper as its `initial_prompt`: the saved words (at most [`MAX_PROMPT_TERMS`]),
/// then the names of the people in the meeting that are not already among them. `None` when there is
/// nothing to say, so a call with no words runs exactly as it did before.
pub fn compose_initial_prompt(terms: &[String], attendees: &[String]) -> Option<String> {
    let mut words: Vec<&str> = terms.iter().take(MAX_PROMPT_TERMS as usize).map(String::as_str).collect();
    for name in attendees {
        let name = name.trim();
        if !name.is_empty() && !words.iter().any(|w| w.to_lowercase() == name.to_lowercase()) {
            words.push(name);
        }
    }
    words.retain(|w| !w.trim().is_empty());
    (!words.is_empty()).then(|| words.join(", "))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_words_and_no_names_is_no_prompt() {
        assert_eq!(compose_initial_prompt(&[], &[]), None);
        assert_eq!(compose_initial_prompt(&v(&["  "]), &v(&[" "])), None);
    }

    #[test]
    fn saved_words_come_first_then_the_attendees_not_already_there() {
        let prompt = compose_initial_prompt(&v(&["Ørsted", "Hjørring"]), &v(&["Mette Fog", "ørsted", "Hjørring"]));
        assert_eq!(prompt.as_deref(), Some("Ørsted, Hjørring, Mette Fog"));
        assert_eq!(compose_initial_prompt(&[], &v(&["Mette Fog"])).as_deref(), Some("Mette Fog"));
    }

    #[test]
    fn saved_words_are_capped_like_the_desktop_prompt() {
        let many: Vec<String> = (0..80).map(|i| format!("ord{i}")).collect();
        let prompt = compose_initial_prompt(&many, &v(&["Mette Fog"])).unwrap();
        assert_eq!(prompt.split(", ").count(), MAX_PROMPT_TERMS as usize + 1);
        assert!(prompt.starts_with("ord0, ord1,") && prompt.contains("ord49") && !prompt.contains("ord50"));
    }

    #[tokio::test]
    async fn prompt_terms_follow_the_dictionary_order_and_cap() {
        let pool = crate::test_support::test_pool().await;
        assert!(prompt_terms(&pool).await.is_empty());
        for t in ["Alpha", "Beta"] {
            DictionaryRepository::create_term(&pool, t).await.unwrap();
        }
        DictionaryRepository::record_correction(&pool, "Beta", "bata", "dictation").await.unwrap();
        assert_eq!(prompt_terms(&pool).await, v(&["Beta", "Alpha"]));
    }
}
