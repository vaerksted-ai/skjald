use log::debug;
use similar::{DiffOp, TextDiff};

/// Common English words that are capitalized by convention (sentence starts, "I", days,
/// etc.) rather than because they're proper nouns or jargon worth remembering.
const STOPWORDS: &[&str] = &[
    "the", "this", "that", "these", "those", "there", "here", "then", "than", "and", "but",
    "for", "with", "from", "into", "onto", "about", "after", "before", "when", "where", "what",
    "which", "while", "would", "could", "should", "shall", "will", "can", "cannot", "not",
    "yes", "okay", "well", "just", "like", "also", "very", "really", "actually", "basically",
    "monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "january",
    "february", "march", "april", "june", "july", "august", "september", "october", "november",
    "december", "today", "tomorrow", "yesterday", "morning", "afternoon", "evening",
];

/// A correction swap is only worth learning from if both sides are short - a real
/// proper-noun correction swaps a word or two, not a paragraph rewrite.
const MAX_HUNK_WORDS: usize = 4;

pub struct Correction {
    pub misheard: String,
    pub corrected: String,
}

/// Compares the text of a UI field right after Skjald pasted `inserted_text` into it
/// (`before`) against the same field's text read back later (`after`), and returns any
/// edits that look like a proper-noun-style correction near where the paste landed.
///
/// Deliberately narrow: only replace-hunks that overlap the word span where `inserted_text`
/// was originally found are considered, and the replacement text must look proper-noun-like
/// (capitalized or a short all-caps acronym). This avoids picking up unrelated edits made
/// elsewhere in the document, and avoids learning ordinary lowercase word-choice corrections.
pub fn detect_corrections(before: &str, after: &str, inserted_text: &str) -> Vec<Correction> {
    if before == after {
        return Vec::new();
    }
    debug!("correction: before={:?} after={:?}", before, after);

    let before_words = tokenize(before);
    let after_words = tokenize(after);
    let inserted_words = tokenize(inserted_text);

    let Some((insert_start, insert_end)) = find_word_span(&before_words, &inserted_words) else {
        debug!("correction: inserted_text {:?} not found in before-text, skipping", inserted_text);
        return Vec::new();
    };

    let diff = TextDiff::from_slices(&before_words, &after_words);

    let mut corrections = Vec::new();
    for op in diff.ops() {
        let DiffOp::Replace {
            old_index,
            old_len,
            new_index,
            new_len,
        } = *op
        else {
            continue;
        };

        let old_range = old_index..old_index + old_len;
        let old_words = &before_words[old_range.clone()];
        // No overlap with the span we know we pasted - ignore, this is an unrelated edit
        // made elsewhere in the document.
        if old_range.start >= insert_end || old_range.end <= insert_start {
            debug!(
                "correction: hunk {:?} outside insert span ({}..{}), ignoring",
                old_words, insert_start, insert_end
            );
            continue;
        }

        if old_len == 0 || new_len == 0 || old_len > MAX_HUNK_WORDS || new_len > MAX_HUNK_WORDS {
            debug!(
                "correction: hunk {:?} rejected, old_len={} new_len={} (max {})",
                old_words, old_len, new_len, MAX_HUNK_WORDS
            );
            continue;
        }

        let new_words = &after_words[new_index..new_index + new_len];
        if !looks_like_correction(new_words) {
            debug!(
                "correction: replacement {:?} (for {:?}) failed proper-noun filter",
                new_words, old_words
            );
            continue;
        }

        debug!("correction: accepted {:?} -> {:?}", old_words, new_words);
        corrections.push(Correction {
            misheard: before_words[old_range].join(" "),
            corrected: new_words.join(" "),
        });
    }

    corrections
}

fn tokenize(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|raw| raw.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|t| !t.is_empty())
        .collect()
}

/// Finds `needle` as a contiguous run inside `haystack`. Prefers the last match, since a
/// just-pasted phrase is more likely to be the most recent occurrence if it also happens to
/// appear earlier in the document.
fn find_word_span(haystack: &[&str], needle: &[&str]) -> Option<(usize, usize)> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }

    (0..=haystack.len() - needle.len())
        .rev()
        .find(|&start| haystack[start..start + needle.len()] == *needle)
        .map(|start| (start, start + needle.len()))
}

/// Every word in the replacement must look proper-noun-like: capitalized, or a short
/// all-caps acronym, and not a common stopword.
fn looks_like_correction(words: &[&str]) -> bool {
    if words.is_empty() {
        return false;
    }

    words.iter().all(|w| {
        let is_capitalized = w.chars().next().is_some_and(|c| c.is_uppercase());
        let is_acronym = w.len() <= 6 && w.chars().all(|c| c.is_uppercase() || c.is_numeric());
        (is_capitalized || is_acronym) && !STOPWORDS.contains(&w.to_lowercase().as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_clean_single_correction() {
        let before = "Let's ask cloud code about the bug.";
        let after = "Let's ask Claude Code about the bug.";
        let corrections = detect_corrections(before, after, "cloud code");

        assert_eq!(corrections.len(), 1);
        assert_eq!(corrections[0].misheard, "cloud code");
        assert_eq!(corrections[0].corrected, "Claude Code");
    }

    #[test]
    fn no_op_when_text_is_unchanged() {
        let text = "Let's ask cloud code about the bug.";
        assert!(detect_corrections(text, text, "cloud code").is_empty());
    }

    #[test]
    fn ignores_edit_unrelated_to_insertion_point() {
        let before = "Notes: cloud code test. Also remember to buy milk today.";
        let after = "Notes: cloud code test. Also remember to buy bread today.";
        assert!(detect_corrections(before, after, "cloud code").is_empty());
    }

    #[test]
    fn rejects_correction_to_lowercase_common_word() {
        let before = "I think we should right this down.";
        let after = "I think we should write this down.";
        assert!(detect_corrections(before, after, "right").is_empty());
    }
}
