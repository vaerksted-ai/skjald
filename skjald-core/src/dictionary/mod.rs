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

/// How many saved words and names the write-up step is told about. Fewer than the speech step, because
/// the on-device model has a small prompt budget on a phone.
const MAX_WRITEUP_TERMS: usize = 30;

/// The line added to the write-up model's context so it spells the saved words and the names of the people in
/// the meeting as the person does. `None` when there are no words and no names, so a write-up with none runs
/// exactly as it did before. Saved words first, then the names not already among them, at most
/// [`MAX_WRITEUP_TERMS`] together.
pub fn compose_writeup_hint(terms: &[String], attendees: &[String]) -> Option<String> {
    let list = compose_initial_prompt(terms, attendees)?;
    let words: Vec<&str> = list.split(", ").take(MAX_WRITEUP_TERMS).collect();
    Some(format!(
        "Spell these names and terms exactly as written here when they appear in the transcript: {}.",
        words.join(", ")
    ))
}

/// How many words the person has corrected in a meeting: what each corrected line changed, added up.
/// A line's own edit is read against the line as the engine wrote it, so correcting the same line twice
/// counts its current difference once. Speaker-only corrections count nothing.
pub async fn corrected_word_count(pool: &SqlitePool, meeting_id: &str) -> usize {
    let rows: Result<Vec<(String, String)>, _> = sqlx::query_as(
        "SELECT t.transcript, e.text FROM transcript_edits e
         JOIN transcripts t ON t.id = e.line_id AND t.meeting_id = e.meeting_id
         WHERE e.meeting_id = ? AND e.text IS NOT NULL",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await;
    match rows {
        Ok(rows) => rows.iter().map(|(original, corrected)| correction::changed_words(original, corrected)).sum(),
        Err(e) => {
            warn!("dictionary: failed to count corrected words for {}: {}", meeting_id, e);
            0
        }
    }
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

    #[test]
    fn the_writeup_hint_names_the_words_and_is_none_without_any() {
        assert_eq!(compose_writeup_hint(&[], &[]), None);
        let hint = compose_writeup_hint(&v(&["Ørsted", "Hjørring"]), &v(&["Mette Fog", "ørsted"])).unwrap();
        assert!(hint.ends_with("Ørsted, Hjørring, Mette Fog."), "{hint}");
        assert_eq!(hint.matches("Ørsted").count(), 1);
    }

    #[test]
    fn the_writeup_hint_is_capped_tighter_than_the_speech_prompt() {
        let many: Vec<String> = (0..80).map(|i| format!("ord{i}")).collect();
        let hint = compose_writeup_hint(&many, &v(&["Mette Fog"])).unwrap();
        assert!(hint.contains("ord29") && !hint.contains("ord30") && !hint.contains("Mette Fog"));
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
