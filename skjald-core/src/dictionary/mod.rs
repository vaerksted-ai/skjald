pub mod correction;
pub mod suggest;

use log::{info, warn};
use sqlx::SqlitePool;

use crate::database::repositories::dictionary::DictionaryRepository;

/// How many top terms to fold into a whisper.cpp initial_prompt.
const MAX_PROMPT_TERMS: i64 = 50;

/// How many saved words and names the write-up step is told about. Fewer than the speech step, because
/// the on-device model has a small prompt budget on a phone.
const MAX_WRITEUP_TERMS: usize = 30;

/// A saved word with how often the person corrected it. A word added by hand and never corrected has 0.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedWord {
    pub term: String,
    pub corrected: i64,
}

impl SavedWord {
    pub fn new(term: &str, corrected: i64) -> Self {
        SavedWord { term: term.to_string(), corrected }
    }
}

/// Every saved word, the most corrected first and, among equals, the most recently used first. That order is
/// what [`pick_words`] relies on for "corrected most or most recently". Empty when there are none or the read
/// fails.
pub async fn prompt_words(pool: &SqlitePool) -> Vec<SavedWord> {
    match DictionaryRepository::words_by_corrections(pool).await {
        Ok(words) => words,
        Err(e) => {
            warn!("dictionary: failed to read prompt words: {}", e);
            Vec::new()
        }
    }
}

/// True when `word` stands in `text` as a whole word or phrase, ignoring case ("AI" is not in "maintain").
fn mentions(text: &str, word: &str) -> bool {
    let word = word.trim().to_lowercase();
    if word.is_empty() {
        return false;
    }
    let text = text.to_lowercase();
    let is_edge = |c: Option<char>| c.map_or(true, |c| !c.is_alphanumeric());
    text.match_indices(&word).any(|(at, hit)| {
        is_edge(text[..at].chars().next_back()) && is_edge(text[at + hit.len()..].chars().next())
    })
}

/// The words to tell a speech or write-up step about this meeting, at most `cap`, in this order:
/// 1. the names of the people in the meeting,
/// 2. saved words that appear in the calendar event's title or description (`event_text`),
/// 3. saved words the person corrected, the most corrected first, then the most recent,
/// 4. every other saved word.
///
/// A word that is in none of the first three groups has nothing to do with this meeting. When the whole list
/// is longer than `cap` those words are left out, so a long list never drowns the words that matter. A list
/// that already fits is sent whole. A name that is also a saved word is written as the person saved it.
pub fn pick_words(saved: &[SavedWord], attendees: &[String], event_text: &str, cap: usize) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut take = |word: &str, group: &mut Vec<String>| {
        let word = word.trim();
        let key = word.to_lowercase();
        if !word.is_empty() && !seen.contains(&key) {
            seen.push(key);
            group.push(word.to_string());
        }
    };
    let spelled = |name: &str| {
        saved.iter().find(|w| w.term.trim().to_lowercase() == name.trim().to_lowercase()).map_or(name.to_string(), |w| w.term.clone())
    };

    let (mut names, mut in_event, mut corrected, mut rest) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for name in attendees {
        take(&spelled(name), &mut names);
    }
    for w in saved.iter().filter(|w| mentions(event_text, &w.term)) {
        take(&w.term, &mut in_event);
    }
    for w in saved.iter().filter(|w| w.corrected > 0) {
        take(&w.term, &mut corrected);
    }
    for w in saved {
        take(&w.term, &mut rest);
    }

    let mut picked = names;
    picked.extend(in_event);
    picked.extend(corrected);
    if picked.len() + rest.len() <= cap {
        picked.extend(rest);
    }
    picked.truncate(cap);
    picked
}

/// The text handed to Whisper as its `initial_prompt` (at most [`MAX_PROMPT_TERMS`] words, picked by
/// [`pick_words`]). `None` when there is nothing to say, so a call with no words runs exactly as it did before.
pub fn compose_initial_prompt(saved: &[SavedWord], attendees: &[String], event_text: &str) -> Option<String> {
    let words = pick_words(saved, attendees, event_text, MAX_PROMPT_TERMS as usize);
    (!words.is_empty()).then(|| words.join(", "))
}

/// The line added to the write-up model's context so it spells the saved words and the names of the people in
/// the meeting as the person does. `None` when there are no words and no names, so a write-up with none runs
/// exactly as it did before. At most [`MAX_WRITEUP_TERMS`] words, picked by [`pick_words`].
pub fn compose_writeup_hint(saved: &[SavedWord], attendees: &[String], event_text: &str) -> Option<String> {
    let words = pick_words(saved, attendees, event_text, MAX_WRITEUP_TERMS);
    (!words.is_empty()).then(|| {
        format!(
            "Spell these names and terms exactly as written here when they appear in the transcript: {}.",
            words.join(", ")
        )
    })
}

/// The calendar event's text for a meeting that was started from one: its title (a meeting is named after
/// its event). Empty for any other meeting. The event's description is not kept on the device, so it is not
/// in it. Read on the device only; it is never sent anywhere.
pub async fn event_text(pool: &SqlitePool, meeting_id: &str) -> String {
    let row: Result<Option<(Option<String>,)>, _> =
        sqlx::query_as("SELECT title FROM meetings WHERE id = ? AND calendar_event_id IS NOT NULL")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await;
    match row {
        Ok(Some((Some(title),))) => title,
        Ok(_) => String::new(),
        Err(e) => {
            warn!("dictionary: failed to read the event title for {}: {}", meeting_id, e);
            String::new()
        }
    }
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

    fn saved(items: &[(&str, i64)]) -> Vec<SavedWord> {
        items.iter().map(|(t, n)| SavedWord::new(t, *n)).collect()
    }

    fn many(n: usize, corrected: i64) -> Vec<SavedWord> {
        (0..n).map(|i| SavedWord::new(&format!("ord{i}"), corrected)).collect()
    }

    #[test]
    fn no_words_and_no_names_is_no_prompt() {
        assert_eq!(compose_initial_prompt(&[], &[], ""), None);
        assert_eq!(compose_initial_prompt(&saved(&[("  ", 0)]), &v(&[" "]), "  "), None);
        assert_eq!(compose_writeup_hint(&[], &[], "Budget"), None);
    }

    #[test]
    fn names_come_first_then_event_words_then_corrected_then_the_rest() {
        let words = saved(&[("Ørsted", 3), ("Hjørring", 0), ("Budget", 0), ("Skjald", 1), ("Vindmølle", 0)]);
        let picked = pick_words(&words, &v(&["Mette Fog"]), "Budget review with Hjørring", 50);
        assert_eq!(picked, v(&["Mette Fog", "Hjørring", "Budget", "Ørsted", "Skjald", "Vindmølle"]));
    }

    #[test]
    fn corrected_words_run_most_corrected_first_and_keep_the_stored_recency_order() {
        // The list is read most corrected first, then most recent first; the picker keeps that order.
        let words = saved(&[("Alpha", 5), ("Beta", 2), ("Gamma", 2), ("Delta", 1)]);
        assert_eq!(pick_words(&words, &[], "", 50), v(&["Alpha", "Beta", "Gamma", "Delta"]));
    }

    #[test]
    fn an_event_word_is_found_as_a_whole_word_in_any_casing() {
        let words = saved(&[("AI", 0), ("Bergman & Co", 0), ("ørsted", 0)]);
        // "AI" is not in "maintain", so with nothing else to go on and a list over the cap, nothing is sent.
        assert!(pick_words(&words, &[], "Weekly maintain plan", 1).is_empty());
        assert_eq!(pick_words(&words, &[], "Call with BERGMAN & CO and Ørsted", 2), v(&["Bergman & Co", "ørsted"]));
    }

    #[test]
    fn a_name_that_is_also_a_saved_word_is_written_as_saved_and_sent_once() {
        let words = saved(&[("Ørsted", 2), ("Mette Fog", 0)]);
        assert_eq!(pick_words(&words, &v(&["ørsted", "mette fog", "Ørsted"]), "", 50), v(&["Ørsted", "Mette Fog"]));
    }

    #[test]
    fn unrelated_never_corrected_words_are_left_out_when_the_list_is_over_the_cap() {
        let mut words = saved(&[("Fog", 4), ("Budget", 0)]);
        words.extend(many(60, 0));
        let picked = pick_words(&words, &v(&["Mette"]), "Budget", 50);
        assert_eq!(picked, v(&["Mette", "Budget", "Fog"]));
    }

    #[test]
    fn a_list_that_fits_under_the_cap_is_sent_whole() {
        let words = many(40, 0);
        assert_eq!(pick_words(&words, &v(&["Mette"]), "", 50).len(), 41);
    }

    #[test]
    fn the_speech_prompt_is_capped_at_50() {
        let prompt = compose_initial_prompt(&many(80, 2), &v(&["Mette Fog"]), "").unwrap();
        let parts: Vec<&str> = prompt.split(", ").collect();
        assert_eq!(parts.len(), 50);
        assert_eq!((parts[0], parts[1], parts[49]), ("Mette Fog", "ord0", "ord48"));
    }

    #[test]
    fn the_writeup_hint_is_capped_at_30_and_names_still_lead() {
        let hint = compose_writeup_hint(&many(80, 2), &v(&["Mette Fog"]), "").unwrap();
        assert!(hint.contains("written here when they appear in the transcript: Mette Fog, ord0,"), "{hint}");
        assert!(hint.contains("ord28") && !hint.contains("ord29,") && !hint.contains("ord30"), "{hint}");
        assert!(hint.ends_with("ord28."), "{hint}");
    }

    #[tokio::test]
    async fn prompt_words_follow_corrections_then_recency() {
        let pool = crate::test_support::test_pool().await;
        assert!(prompt_words(&pool).await.is_empty());
        DictionaryRepository::create_term(&pool, "Alpha").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Beta", "bata", "dictation").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Gamma", "gama", "dictation").await.unwrap();
        DictionaryRepository::record_correction(&pool, "Gamma", "gama", "dictation").await.unwrap();
        assert_eq!(prompt_words(&pool).await, saved(&[("Gamma", 2), ("Beta", 1), ("Alpha", 0)]));
    }

    #[tokio::test]
    async fn correcting_a_word_added_by_hand_counts_that_correction_once() {
        let pool = crate::test_support::test_pool().await;
        DictionaryRepository::create_term(&pool, "Hjørring").await.unwrap();
        assert_eq!(prompt_words(&pool).await, saved(&[("Hjørring", 0)]));
        DictionaryRepository::record_correction(&pool, "hjørring", "jørring", "correction").await.unwrap();
        assert_eq!(prompt_words(&pool).await[0].corrected, 1);
        DictionaryRepository::record_correction(&pool, "Hjørring", "jorring", "correction").await.unwrap();
        assert_eq!(prompt_words(&pool).await[0].corrected, 2);
    }
}
