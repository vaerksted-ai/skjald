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

/// A common word that is capitalised by convention, not because it is a name.
pub fn is_stopword(word: &str) -> bool {
    STOPWORDS.contains(&word.to_lowercase().as_str())
}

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

/// Words of a transcript line for comparing an original with its correction. Like
/// `tokenize`, but an "&" stays a word so a name such as "Bergman & Co" survives whole.
fn line_words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .map(|raw| raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '&'))
        .filter(|t| !t.is_empty())
        .collect()
}

/// What a corrected transcript line taught: each word or short phrase of `original` that
/// `corrected` replaced (misheard) and what it became (corrected). Only replacements of
/// up to `MAX_HUNK_WORDS` words either side count, so rewriting a sentence teaches
/// nothing. `only_proper_nouns` applies the same proper-noun filter as dictation (used
/// when the app learns on its own); when the user asked for the word to be added it is
/// off, and any replaced word counts.
pub fn line_edit_corrections(original: &str, corrected: &str, only_proper_nouns: bool) -> Vec<Correction> {
    if original == corrected {
        return Vec::new();
    }
    let before = line_words(original);
    let after = line_words(corrected);
    let diff = TextDiff::from_slices(&before, &after);

    let mut out = Vec::new();
    for op in diff.ops() {
        let DiffOp::Replace { old_index, old_len, new_index, new_len } = *op else { continue };
        if old_len == 0 || new_len == 0 || old_len > MAX_HUNK_WORDS || new_len > MAX_HUNK_WORDS {
            continue;
        }
        let old_words = &before[old_index..old_index + old_len];
        let new_words = &after[new_index..new_index + new_len];
        // A lone "&" is not a word to learn.
        if !new_words.iter().any(|w| w.chars().any(char::is_alphanumeric)) {
            continue;
        }
        if only_proper_nouns && !looks_like_correction(new_words) {
            continue;
        }
        out.push(Correction { misheard: old_words.join(" "), corrected: new_words.join(" ") });
    }
    out
}

/// How many words a correction changed in a line: for each stretch that differs, the longer of what was
/// there and what it became (a swapped word counts 1, "cloud code" to "Claude Code" counts 2, an added or
/// removed word counts 1). 0 when the text is the same. Unlike `line_edit_corrections` there is no size
/// limit and no proper-noun filter: this counts the person's work, it does not decide what to learn.
pub fn changed_words(original: &str, corrected: &str) -> usize {
    if original == corrected {
        return 0;
    }
    let before = line_words(original);
    let after = line_words(corrected);
    TextDiff::from_slices(&before, &after)
        .ops()
        .iter()
        .map(|op| match *op {
            DiffOp::Equal { .. } => 0,
            DiffOp::Delete { old_len, .. } => old_len,
            DiffOp::Insert { new_len, .. } => new_len,
            DiffOp::Replace { old_len, new_len, .. } => old_len.max(new_len),
        })
        .sum()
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

    words.iter().filter(|w| **w != "&").all(|w| {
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
    fn a_line_correction_keeps_a_name_with_an_ampersand_whole() {
        let got = line_edit_corrections("We met Bergmann at noon.", "We met Bergman & Co at noon.", false);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].misheard, "Bergmann");
        assert_eq!(got[0].corrected, "Bergman & Co");
    }

    #[test]
    fn an_explicit_line_correction_learns_any_word_but_the_automatic_one_is_picky() {
        let before = "I think we should right this down.";
        let after = "I think we should write this down.";
        let explicit = line_edit_corrections(before, after, false);
        assert_eq!(explicit.len(), 1);
        assert_eq!((explicit[0].misheard.as_str(), explicit[0].corrected.as_str()), ("right", "write"));
        assert!(line_edit_corrections(before, after, true).is_empty());
        // A proper noun passes both.
        assert_eq!(line_edit_corrections("ask cloud about it", "ask Claude about it", true).len(), 1);
    }

    #[test]
    fn a_line_correction_ignores_punctuation_and_rewrites() {
        assert!(line_edit_corrections("Hello there.", "Hello there", false).is_empty());
        assert!(line_edit_corrections("Hello there.", "Hello there.", false).is_empty());
        // A rewrite of more than a few words teaches nothing.
        assert!(line_edit_corrections("one two three four five six", "alpha beta gamma delta epsilon zeta", false).is_empty());
        // Only adding a word is not a replacement.
        assert!(line_edit_corrections("met Bergmann", "met Bergmann today", false).is_empty());
    }

    #[test]
    fn rejects_correction_to_lowercase_common_word() {
        let before = "I think we should right this down.";
        let after = "I think we should write this down.";
        assert!(detect_corrections(before, after, "right").is_empty());
    }

    #[test]
    fn changed_words_counts_the_words_a_correction_touched() {
        assert_eq!(changed_words("same line", "same line"), 0);
        // Only punctuation or case of the line's ends: words are compared as written, punctuation is dropped.
        assert_eq!(changed_words("Hello there.", "Hello there"), 0);
        assert_eq!(changed_words("ask cloud about it", "ask Claude about it"), 1);
        assert_eq!(changed_words("ask cloud code about it", "ask Claude Code about it"), 2);
        // Added and removed words count too.
        assert_eq!(changed_words("met Bergmann", "met Bergmann today"), 1);
        assert_eq!(changed_words("met Bergmann today", "met Bergmann"), 1);
        // A rewrite counts what was rewritten, with no size limit.
        assert_eq!(changed_words("one two three four five six", "alpha beta gamma delta epsilon zeta"), 6);
    }
}
