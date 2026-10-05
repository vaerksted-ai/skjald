//! How sure the engine was of a transcript line, from the engine's OWN word-piece probabilities
//! (Whisper's token probabilities). Nothing here estimates or invents a value: an engine that gives
//! no probabilities gives `None`, and the row keeps a NULL confidence.
//!
//! Moved from the Tauri app (`audio/transcription/confidence.rs`); pure, so the aggregation and the
//! threshold are tested without a model.

pub use crate::sessions::confidence::{is_low_confidence, range_matches, LOW_CONFIDENCE_BELOW};

/// Probabilities are clamped to this before the log, so one exact zero cannot pull a
/// whole line to 0.
const MIN_PROB: f64 = 1e-6;


/// One piece the engine wrote (a Whisper token, a Parakeet SentencePiece) and the
/// probability it gave it. `piece` is the raw text: a leading space (or the
/// SentencePiece marker) says a new word starts here.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoredToken {
    pub piece: String,
    pub prob: f32,
}

impl ScoredToken {
    pub fn new(piece: impl Into<String>, prob: f32) -> Self {
        Self { piece: piece.into(), prob }
    }
}

/// The word the engine was least sure of. `start`/`end` are Unicode scalar offsets
/// into the line text (end exclusive), not byte offsets.
#[derive(Debug, Clone, PartialEq)]
pub struct UncertainWord {
    pub text: String,
    pub start: usize,
    pub end: usize,
    pub probability: f32,
}

/// What the engine knew about one line.
#[derive(Debug, Clone, PartialEq)]
pub struct LineConfidence {
    /// 0..1.
    pub confidence: f32,
    pub uncertain: Option<UncertainWord>,
}

/// Whisper and SentencePiece both mark special pieces in text; they carry no words.
fn is_special_piece(piece: &str) -> bool {
    let t = piece.trim();
    (t.starts_with("[_") && t.ends_with(']')) || (t.starts_with("<|") && t.ends_with("|>")) || t == "<unk>"
}

/// Punctuation and spacing pieces are not part of "how sure was it of what was said":
/// choosing a comma over a full stop is not mishearing a word. U+FFFD counts as a
/// letter: it is half of a multi-byte character split across pieces.
fn carries_a_word(piece: &str) -> bool {
    piece.chars().any(|c| c.is_alphanumeric() || c == '\u{FFFD}')
}

struct Word {
    text: String,
    log_p: f64,
    pieces: usize,
}

fn group_words(tokens: &[ScoredToken]) -> (Vec<Word>, usize) {
    let mut words: Vec<Word> = Vec::new();
    let mut scored = 0usize;
    let mut open = false; // the last word can still take more pieces

    for token in tokens {
        if is_special_piece(&token.piece) {
            continue;
        }
        let piece = token.piece.replace('\u{2581}', " ");
        let starts_word = piece.starts_with(char::is_whitespace);
        if starts_word || !open {
            words.push(Word { text: String::new(), log_p: 0.0, pieces: 0 });
            open = true;
        }
        // `open` implies a last word exists.
        let word = words.last_mut().expect("a word was just opened");
        word.text.push_str(piece.trim());
        if carries_a_word(&piece) {
            let p = (token.prob as f64).clamp(MIN_PROB, 1.0);
            word.log_p += p.ln();
            word.pieces += 1;
            scored += 1;
        }
    }
    words.retain(|w| w.pieces > 0);
    (words, scored)
}

fn edge_trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| !c.is_alphanumeric() && c != '\u{FFFD}')
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric()
}

/// Where the `occurrence`-th whole-word match of `word` stands in `text`, as Unicode
/// scalar offsets (end exclusive).
fn locate_word(text: &str, word: &str, occurrence: usize) -> Option<(usize, usize)> {
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = word.chars().collect();
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let mut seen = 0usize;
    for i in 0..=hay.len() - needle.len() {
        if hay[i..i + needle.len()] != needle[..] {
            continue;
        }
        let before_ok = i == 0 || !is_word_char(hay[i - 1]);
        let after_ok = i + needle.len() == hay.len() || !is_word_char(hay[i + needle.len()]);
        if before_ok && after_ok {
            if seen == occurrence {
                return Some((i, i + needle.len()));
            }
            seen += 1;
        }
    }
    None
}

/// The line's confidence and least-certain word, from the pieces the engine wrote.
/// `text` is the line as it will be stored (the offsets refer to it).
///
/// Pieces are grouped into words (a leading space, or the SentencePiece marker, starts
/// one) and a word's probability is its pieces' probabilities multiplied: the chance the
/// engine had of writing exactly that word. Punctuation, special and spacing pieces are
/// left out: choosing a comma over a full stop is not mishearing a word.
///
/// The line's confidence is the lowest of those word probabilities. Not the mean of the
/// pieces: over a whole sentence one badly heard name among twenty sure words barely
/// moves an average (0.3 among nineteen 1.0s averages 0.94), and that name is exactly
/// what the line should be flagged for. Weakest link is also what the Edit dialog says:
/// the percentage is the engine's confidence in the word it names.
///
/// `None` when no piece carried a word. The uncertain word is that weakest word, reported
/// only when the line is low confidence and the word can be found in `text`.
pub fn summarize(tokens: &[ScoredToken], text: &str) -> Option<LineConfidence> {
    let (words, scored) = group_words(tokens);
    if scored == 0 {
        return None;
    }

    let mut weakest: Option<(usize, f32)> = None; // (index into words, joint probability)
    for (i, w) in words.iter().enumerate() {
        let prob = (w.log_p.exp() as f32).clamp(0.0, 1.0);
        if weakest.map_or(true, |(_, p)| prob < p) {
            weakest = Some((i, prob));
        }
    }
    let (index, confidence) = weakest?;

    let uncertain = if is_low_confidence(Some(confidence)) {
        let word = edge_trimmed(&words[index].text);
        if word.is_empty() {
            None
        } else {
            // Which occurrence of the word this is, so a repeated word is found where it is.
            let occurrence = words[..index].iter().filter(|w| edge_trimmed(&w.text) == word).count();
            locate_word(text, word, occurrence)
                .map(|(start, end)| UncertainWord { text: word.to_string(), start, end, probability: confidence })
        }
    } else {
        None
    };

    Some(LineConfidence { confidence, uncertain })
}

/// The key a line's score is stored under: its start in ms, rounded.
pub fn score_key(start_ms: f64) -> i64 {
    start_ms.round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(piece: &str, prob: f32) -> ScoredToken {
        ScoredToken::new(piece, prob)
    }

    fn approx(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{} != {}", a, b);
    }

    #[test]
    fn confidence_is_the_probability_of_the_least_certain_word() {
        let tokens = [t(" We", 0.9), t(" met", 0.4), t(" Bergmann", 0.1)];
        let got = summarize(&tokens, "We met Bergmann").unwrap();
        approx(got.confidence, 0.1);
        let word = got.uncertain.unwrap();
        assert_eq!(word.text, "Bergmann");
        approx(word.probability, 0.1);
    }

    #[test]
    fn one_unsure_name_in_a_long_sure_line_still_flags_the_line() {
        // An average would say 0.94 here.
        let mut tokens: Vec<ScoredToken> = (0..19).map(|i| t(&format!(" w{}", i), 1.0)).collect();
        tokens.push(t(" Bergmann", 0.3));
        let text: String = (0..19).map(|i| format!("w{} ", i)).collect::<String>() + "Bergmann";
        let got = summarize(&tokens, &text).unwrap();
        approx(got.confidence, 0.3);
        assert!(is_low_confidence(Some(got.confidence)));
        assert_eq!(got.uncertain.unwrap().text, "Bergmann");
    }

    #[test]
    fn a_line_of_sure_pieces_is_near_one_and_not_low() {
        let tokens = [t(" Hello", 0.99), t(" there", 0.98)];
        let got = summarize(&tokens, "Hello there").unwrap();
        approx(got.confidence, 0.98);
        assert!(got.uncertain.is_none());
        assert!(!is_low_confidence(Some(got.confidence)));
    }

    #[test]
    fn punctuation_special_and_spacing_pieces_do_not_count() {
        let with = [
            t("[_BEG_]", 0.01),
            t(" Hi", 0.8),
            t(",", 0.05),
            t(" there", 0.8),
            t(" ", 0.02),
            t("<|endoftext|>", 0.01),
            t(".", 0.1),
        ];
        let without = [t(" Hi", 0.8), t(" there", 0.8)];
        approx(
            summarize(&with, "Hi, there.").unwrap().confidence,
            summarize(&without, "Hi there").unwrap().confidence,
        );
    }

    #[test]
    fn no_word_pieces_means_no_confidence() {
        assert_eq!(summarize(&[], ""), None);
        assert_eq!(summarize(&[t(" ", 0.9), t(".", 0.9)], "."), None);
        assert_eq!(summarize(&[t("[_BEG_]", 0.9)], ""), None);
    }

    #[test]
    fn a_zero_probability_is_clamped_not_fatal() {
        let got = summarize(&[t(" a", 0.0), t(" b", 1.0)], "a b").unwrap();
        assert!(got.confidence > 0.0 && got.confidence < 0.01);
    }

    #[test]
    fn pieces_join_into_words_and_the_word_is_scored_jointly() {
        // " Berg" + "mann" is one word at 0.9 * 0.3 = 0.27, worse than " met" at 0.4.
        let tokens = [t(" met", 0.6), t(" Berg", 0.9), t("mann", 0.3), t(",", 0.9)];
        let got = summarize(&tokens, "met Bergmann,").unwrap();
        approx(got.confidence, 0.27);
        let word = got.uncertain.unwrap();
        assert_eq!(word.text, "Bergmann");
        approx(word.probability, 0.27);
        assert_eq!((word.start, word.end), (4, 12));
    }

    #[test]
    fn sentencepiece_markers_start_words_too() {
        let tokens = [t("\u{2581}Vi", 0.9), t("\u{2581}Berg", 0.2), t("mann", 0.5)];
        let got = summarize(&tokens, "Vi Bergmann").unwrap();
        assert_eq!(got.uncertain.unwrap().text, "Bergmann");
    }

    #[test]
    fn a_line_that_is_not_low_confidence_reports_no_uncertain_word() {
        let tokens = [t(" All", 0.9), t(" good", 0.6)];
        let got = summarize(&tokens, "All good").unwrap();
        approx(got.confidence, 0.6);
        assert!(got.uncertain.is_none());
        // Exactly at the threshold is not low.
        let at = summarize(&[t(" edge", LOW_CONFIDENCE_BELOW)], "edge").unwrap();
        assert!(at.uncertain.is_none());
        assert!(!is_low_confidence(Some(at.confidence)));
    }

    #[test]
    fn a_repeated_uncertain_word_is_found_where_it_is() {
        let tokens = [t(" Berg", 0.9), t(" said", 0.9), t(" Berg", 0.2)];
        let word = summarize(&tokens, "Berg said Berg").unwrap().uncertain.unwrap();
        assert_eq!((word.start, word.end), (10, 14));
    }

    #[test]
    fn offsets_count_characters_not_bytes() {
        let tokens = [t(" På", 0.9), t(" Bjørn", 0.2)];
        let word = summarize(&tokens, "På Bjørn").unwrap().uncertain.unwrap();
        assert_eq!((word.start, word.end), (3, 8));
        assert!(range_matches("På Bjørn", "Bjørn", 3, 8));
        assert!(!range_matches("På Bjørn", "Bjorn", 3, 8));
        assert!(!range_matches("På Bjørn", "Bjørn", 2, 7));
    }

    #[test]
    fn a_word_that_is_not_in_the_final_text_is_dropped_but_the_score_stays() {
        let tokens = [t(" ok", 0.9), t(" Zork", 0.1)];
        let got = summarize(&tokens, "ok").unwrap();
        assert!(got.uncertain.is_none());
        assert!(got.confidence < 0.4);
    }

    #[test]
    fn substrings_of_other_words_do_not_match() {
        let tokens = [t(" Bergmann", 0.9), t(" Berg", 0.1)];
        let word = summarize(&tokens, "Bergmann Berg").unwrap().uncertain.unwrap();
        assert_eq!((word.start, word.end), (9, 13));
    }

    #[test]
    fn the_threshold_is_strict_and_a_missing_confidence_is_never_low() {
        assert!(is_low_confidence(Some(0.41)));
        assert!(is_low_confidence(Some(0.0)));
        assert!(!is_low_confidence(Some(LOW_CONFIDENCE_BELOW)));
        assert!(!is_low_confidence(Some(0.9)));
        assert!(!is_low_confidence(None));
    }
}
