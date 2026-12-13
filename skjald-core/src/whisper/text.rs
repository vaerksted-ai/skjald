//! Cleans what Whisper hallucinates on silence and noise: repetition loops and the stock phrases it
//! learned from subtitles. Moved from the Tauri app's `whisper_engine` so every host cleans the same
//! way. Pure text, no model.

use std::collections::{HashMap, HashSet};

// Enhanced function to clean repetitive text patterns and meaningless outputs
pub fn clean_repetitive_text(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }

    // Check for obviously meaningless patterns first
    if is_meaningless_output(text) {
        // Performance optimization: reduce meaningless output logging to debug level
        log::debug!("Detected meaningless output, returning empty: '{}'", text);
        return String::new();
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 3 {
        return text.to_string();
    }

    // Enhanced repetition detection with sliding window
    let cleaned_words = remove_word_repetitions(&words);

    // Remove phrase repetitions with more sophisticated detection
    let cleaned_words = remove_phrase_repetitions(&cleaned_words);

    // Check for overall repetition ratio
    let final_text = cleaned_words.join(" ");
    if calculate_repetition_ratio(&final_text) > 0.7 {
        // Performance optimization: reduce repetition ratio logging to debug level
        log::debug!("High repetition ratio detected, filtering out: '{}'", final_text);
        return String::new();
    }

    final_text
}

/// A stock phrase Whisper makes up, and how many other words the line may hold and still be only that
/// phrase. A subtitle credit carries a name after it, so it gets more room than a sign-off or a sound label.
const STOCK_CREDIT_EXTRA_WORDS: usize = 6;
const STOCK_PHRASE_EXTRA_WORDS: usize = 2;

/// Words of `text` once `pattern` is taken out of it (both lowercase).
fn words_outside(text_lower: &str, pattern: &str) -> usize {
    text_lower
        .replace(pattern, " ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .count()
}

// Check for obviously meaningless patterns
fn is_meaningless_output(text: &str) -> bool {
    let text_lower = text.to_lowercase();

    // A stock phrase only counts when it is (nearly) the whole line. A real sentence that happens to
    // contain "laughter" or "tak fordi du lyttede med" is speech, and dropping it would lose up to 25
    // seconds of a meeting without a trace.
    let meaningless_patterns: [(&str, usize); 15] = [
        ("thank you for watching", STOCK_PHRASE_EXTRA_WORDS),
        ("thanks for watching", STOCK_PHRASE_EXTRA_WORDS),
        ("like and subscribe", STOCK_PHRASE_EXTRA_WORDS),
        ("music playing", STOCK_PHRASE_EXTRA_WORDS),
        ("applause", STOCK_PHRASE_EXTRA_WORDS),
        ("laughter", STOCK_PHRASE_EXTRA_WORDS),
        ("um um um", STOCK_PHRASE_EXTRA_WORDS),
        ("uh uh uh", STOCK_PHRASE_EXTRA_WORDS),
        ("ah ah ah", STOCK_PHRASE_EXTRA_WORDS),
        // Danish subtitle credits and sign-offs Whisper makes up on silence.
        ("danske tekster af", STOCK_CREDIT_EXTRA_WORDS),
        ("tak fordi du lyttede med", STOCK_PHRASE_EXTRA_WORDS),
        ("tak fordi i lyttede med", STOCK_PHRASE_EXTRA_WORDS),
        ("tak fordi du så med", STOCK_PHRASE_EXTRA_WORDS),
        ("tak fordi i så med", STOCK_PHRASE_EXTRA_WORDS),
        ("amara.org", STOCK_CREDIT_EXTRA_WORDS),
    ];

    for (pattern, extra_words) in &meaningless_patterns {
        if text_lower.contains(pattern) && words_outside(&text_lower, pattern) <= *extra_words {
            return true;
        }
    }

    // Check if text is mostly the same character or very short repetitive patterns
    let unique_chars: HashSet<char> = text.chars().collect();
    if unique_chars.len() <= 3 && text.len() > 10 {
        return true;
    }

    false
}

/// A word with a digit in it is a figure ("100", "2026", "9.30"). Saying one twice in a row is not a loop.
fn has_digit(word: &str) -> bool {
    word.chars().any(|c| c.is_ascii_digit())
}

/// Lowercase words of `s` with punctuation taken out, joined by single spaces.
fn plain(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// True when `text` is nothing but the hint list read back: three or more of the prompt's own
/// comma separated terms, next to each other and in the prompt's order. Whisper does this when it hears
/// nothing, and the saved words and invite names are exactly what the hint holds. Two terms are not
/// enough: a person can say a full name on its own.
pub fn is_prompt_echo(text: &str, prompt: &str) -> bool {
    let terms: Vec<String> = prompt.split(',').map(plain).filter(|t| !t.is_empty()).collect();
    if terms.len() < 3 {
        return false;
    }
    let spoken = plain(text);
    if spoken.is_empty() {
        return false;
    }
    for start in 0..terms.len() {
        let mut run = String::new();
        for (n, term) in terms[start..].iter().enumerate() {
            if !run.is_empty() {
                run.push(' ');
            }
            run.push_str(term);
            if n >= 2 && run == spoken {
                return true;
            }
            if run.len() >= spoken.len() {
                break;
            }
        }
    }
    false
}

// Enhanced word repetition removal
fn remove_word_repetitions<'a>(words: &'a [&'a str]) -> Vec<&'a str> {
    let mut cleaned_words = Vec::new();
    let mut i = 0;

    while i < words.len() {
        let current_word = words[i];
        let mut repeat_count = 1;

        // Count consecutive repetitions of the same word
        while i + repeat_count < words.len() && words[i + repeat_count] == current_word {
            repeat_count += 1;
        }

        // If a word is repeated 2+ times, only keep one instance. Figures are left alone: "100 100" can be
        // a price said twice, and collapsing it would change the number.
        if repeat_count >= 2 && !has_digit(current_word) {
            cleaned_words.push(current_word);
            i += repeat_count;
        } else {
            cleaned_words.push(current_word);
            i += 1;
        }
    }

    cleaned_words
}

// Enhanced phrase repetition removal with variable length detection
fn remove_phrase_repetitions<'a>(words: &'a [&'a str]) -> Vec<&'a str> {
    if words.len() < 4 {
        return words.to_vec();
    }

    let mut final_words = Vec::new();
    let mut i = 0;

    while i < words.len() {
        let mut phrase_found = false;

        // Check for 2-word to 5-word phrase repetitions
        for phrase_len in 2..=std::cmp::min(5, (words.len() - i) / 2) {
            if i + phrase_len * 2 <= words.len() {
                let phrase1 = &words[i..i + phrase_len];
                let phrase2 = &words[i + phrase_len..i + phrase_len * 2];

                if phrase1 == phrase2 && !phrase1.iter().any(|w| has_digit(w)) {
                    // Add the phrase once and skip the repetition
                    final_words.extend_from_slice(phrase1);
                    i += phrase_len * 2;
                    phrase_found = true;
                    break;
                }
            }
        }

        if !phrase_found {
            final_words.push(words[i]);
            i += 1;
        }
    }

    final_words
}

// Calculate repetition ratio in text
fn calculate_repetition_ratio(text: &str) -> f32 {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 4 {
        return 0.0;
    }

    let mut word_counts = HashMap::new();
    for word in &words {
        *word_counts.entry(word.to_lowercase()).or_insert(0) += 1;
    }

    let total_words = words.len() as f32;
    let repeated_words: usize = word_counts.values().map(|&count| if count > 1 { count - 1 } else { 0 }).sum();

    repeated_words as f32 / total_words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_hallucinations_become_empty() {
        assert_eq!(clean_repetitive_text("Thank you for watching!"), "");
        assert_eq!(clean_repetitive_text("aaaaaaaaaaaaaaa"), "");
    }

    #[test]
    fn danish_stock_hallucinations_become_empty() {
        assert_eq!(clean_repetitive_text("Danske tekster af Nicolai Winther"), "");
        assert_eq!(clean_repetitive_text("DANSKE TEKSTER AF NICOLAI WINTHER."), "");
        assert_eq!(clean_repetitive_text("Tak fordi du lyttede med"), "");
        assert_eq!(clean_repetitive_text("Tak fordi du lyttede med!"), "");
        assert_eq!(clean_repetitive_text("... tak fordi du lyttede med."), "");
        assert_eq!(clean_repetitive_text("TAK FORDI DU LYTTEDE MED"), "");
    }

    #[test]
    fn ordinary_danish_speech_is_untouched() {
        let s = "Tak for sidst, jeg har lyttet med hele vejen, og det lyder fornuftigt.";
        assert_eq!(clean_repetitive_text(s), s);
        let s = "Vi skal have talt om budgettet i næste uge, tak.";
        assert_eq!(clean_repetitive_text(s), s);
    }

    #[test]
    fn a_real_sentence_with_a_stock_phrase_in_it_is_kept() {
        // Dropping these would lose seconds of a meeting with nothing to show for it.
        for s in [
            "Der var latter og laughter i lokalet, men vi nåede at tale om budgettet bagefter.",
            "Tak fordi du lyttede med, vi ses i morgen klokken ni til budgetmødet i udvalget.",
            "The applause ended and then the chair read out the three items on the agenda.",
        ] {
            assert_eq!(clean_repetitive_text(s), s);
        }
        // A credit with a longer name after it is still only a credit.
        assert_eq!(clean_repetitive_text("Danske tekster af Nicolai Winther Jensen"), "");
        assert_eq!(clean_repetitive_text("[Applause]"), "");
        assert_eq!(clean_repetitive_text("Thank you for watching."), "");
    }

    #[test]
    fn figures_said_twice_are_not_merged() {
        assert_eq!(clean_repetitive_text("Prisen er 100 100 kroner i alt"), "Prisen er 100 100 kroner i alt");
        assert_eq!(clean_repetitive_text("Mødet er den 10 20 10 20 om morgenen"), "Mødet er den 10 20 10 20 om morgenen");
        // Words still collapse.
        assert_eq!(clean_repetitive_text("vi vi vi skal gå"), "vi skal gå");
    }

    #[test]
    fn the_hint_list_read_back_is_not_a_line() {
        let prompt = "Hjørring, Ørsted, Mette Fog, Kasper";
        assert!(is_prompt_echo("Hjørring, Ørsted, Mette Fog.", prompt));
        assert!(is_prompt_echo("ørsted mette fog kasper", prompt));
        assert!(is_prompt_echo("Hjørring Ørsted Mette Fog Kasper", prompt));
        // A person can say one or two of the words, or a full name, and that is speech.
        assert!(!is_prompt_echo("Mette Fog", prompt));
        assert!(!is_prompt_echo("Hjørring, Ørsted", prompt));
        assert!(!is_prompt_echo("Hjørring, Ørsted, og så videre", prompt));
        // Not in the prompt's order, or with something else in between.
        assert!(!is_prompt_echo("Ørsted, Hjørring, Mette Fog", prompt));
        // Fewer than three terms in the prompt: nothing to echo.
        assert!(!is_prompt_echo("Hjørring, Ørsted", "Hjørring, Ørsted"));
        assert!(!is_prompt_echo("", prompt));
    }

    #[test]
    fn repeated_words_and_phrases_collapse() {
        assert_eq!(clean_repetitive_text("we we we should should go"), "we should go");
        assert_eq!(clean_repetitive_text("let us go now let us go now ok"), "let us go now ok");
    }

    #[test]
    fn ordinary_speech_is_untouched() {
        let s = "Hello world, this is a plain sentence about the budget.";
        assert_eq!(clean_repetitive_text(s), s);
    }
}
