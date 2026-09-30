// audio/transcription/confidence.rs
//
// How sure the engine was of a transcript line, from the engine's OWN word-piece
// probabilities (Whisper's token probabilities, Parakeet's softmax over its
// vocabulary). Nothing here estimates or invents a value: an engine that gives no
// probabilities gives `None`, and the row keeps a NULL confidence.
//
// Everything in this file is pure (no engine, no database) so the aggregation and
// the threshold can be tested without a model. The live-recording hand-off at the
// bottom is the only state.

use crate::api::TranscriptSegment;
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::Mutex;

/// A line is "low confidence" when its confidence is below this.
///
/// A line's confidence is the probability of its least certain word (see [`summarize`]),
/// so this says: the engine was less sure than a coin flip of at least one word on the
/// line. That is the moment a person should look, and it is the number the Edit dialog
/// shows next to the word ("Low confidence · 41%. It heard "Bergmann"").
///
/// What real Whisper output looked like (large-v3-turbo, this repo's test clip): clear
/// speech 0.66 at its least sure word (a first name it spelled "Meta" for "Mette") and 0.94
/// or more when it had no such word; the same clip reversed (Whisper invents fluent
/// English from it) 0.40; the clip drowned in noise 0.21 ("エンディング"). Whisper is
/// over-confident, so 0.5 catches the garbled lines and lets a merely uncertain name
/// through; 0.7 would catch that too, at the price of flagging more ordinary lines. It is
/// the one number to tune once there is real meeting audio to tune on.
pub const LOW_CONFIDENCE_BELOW: f32 = 0.5;

/// Probabilities are clamped to this before the log, so one exact zero cannot pull a
/// whole line to 0.
const MIN_PROB: f64 = 1e-6;

/// `lowConfidence`: a known confidence under the threshold. A missing confidence is
/// never low (nothing is known, so nothing is claimed).
pub fn is_low_confidence(confidence: Option<f32>) -> bool {
    confidence.is_some_and(|c| c < LOW_CONFIDENCE_BELOW)
}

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

impl LineConfidence {
    /// Copies this onto a segment about to be stored.
    pub fn apply_to(&self, segment: &mut TranscriptSegment) {
        segment.confidence = Some(self.confidence);
        match &self.uncertain {
            Some(w) => {
                segment.uncertain_word = Some(w.text.clone());
                segment.uncertain_start = Some(w.start as u32);
                segment.uncertain_end = Some(w.end as u32);
            }
            None => {
                segment.uncertain_word = None;
                segment.uncertain_start = None;
                segment.uncertain_end = None;
            }
        }
    }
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

/// True when `text` really has `word` at `start..end` (Unicode scalar offsets). Stored
/// offsets are checked with this before they are shown, because text can be edited or
/// cleaned after the engine wrote it.
pub fn range_matches(text: &str, word: &str, start: usize, end: usize) -> bool {
    if end <= start || end - start != word.chars().count() {
        return false;
    }
    text.chars().skip(start).take(end - start).eq(word.chars())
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

// ---------------------------------------------------------------------------
// Live recording hand-off
// ---------------------------------------------------------------------------
//
// A live line travels worker -> `transcript-update` event -> the screen -> save. The
// screen echoes `confidence` back but not the uncertain word, so the worker also keeps
// what it knew here, keyed by the line's start time, and the save reads it back. Losing
// this (a crash before the save) costs the uncertain word, never correctness.

static LIVE: Lazy<Mutex<HashMap<i64, LineConfidence>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn live_key(audio_start_seconds: f64) -> i64 {
    (audio_start_seconds * 1000.0).round() as i64
}

/// A new recording starts: forget the last one's lines.
pub fn live_reset() {
    if let Ok(mut map) = LIVE.lock() {
        map.clear();
    }
}

pub fn live_record(audio_start_seconds: f64, confidence: &LineConfidence) {
    if let Ok(mut map) = LIVE.lock() {
        map.insert(live_key(audio_start_seconds), confidence.clone());
    }
}

/// Fills in the confidence of segments about to be saved from a live recording. A line
/// the worker scored takes the worker's numbers (the screen only echoes them); a line it
/// never saw keeps whatever the caller sent. The uncertain word is only kept when it
/// still stands where the engine put it.
pub fn live_apply(segments: &mut [TranscriptSegment]) {
    let Ok(map) = LIVE.lock() else { return };
    for segment in segments.iter_mut() {
        let Some(start) = segment.audio_start_time else { continue };
        let Some(known) = map.get(&live_key(start)) else { continue };
        known.apply_to(segment);
        sanitize(segment);
    }
}

/// Drops an uncertain word that does not stand where it says in the segment's text.
pub fn sanitize(segment: &mut TranscriptSegment) {
    let keep = match (&segment.uncertain_word, segment.uncertain_start, segment.uncertain_end) {
        (Some(word), Some(start), Some(end)) => range_matches(&segment.text, word, start as usize, end as usize),
        _ => false,
    };
    if !keep {
        segment.uncertain_word = None;
        segment.uncertain_start = None;
        segment.uncertain_end = None;
    }
    if let Some(c) = segment.confidence {
        if !c.is_finite() {
            segment.confidence = None;
        } else {
            segment.confidence = Some(c.clamp(0.0, 1.0));
        }
    }
}

/// Confidence of lines produced in a batch (import, transcribe again), keyed by the
/// line's start in milliseconds, so it can ride along while other code de-duplicates and
/// re-times the lines.
pub type ScoreMap = HashMap<i64, LineConfidence>;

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

    fn segment(start: f64, text: &str) -> TranscriptSegment {
        TranscriptSegment {
            id: "s".into(),
            text: text.into(),
            timestamp: "t".into(),
            audio_start_time: Some(start),
            audio_end_time: None,
            duration: None,
            confidence: None,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        }
    }

    #[test]
    fn a_live_line_takes_what_the_worker_knew() {
        let tokens = [t(" met", 0.9), t(" Bergmann", 0.1)];
        let known = summarize(&tokens, "met Bergmann").unwrap();
        live_record(12.3, &known);

        let mut segments = vec![segment(12.3, "met Bergmann"), segment(50.0, "other")];
        segments[1].confidence = Some(0.7);
        live_apply(&mut segments);
        assert_eq!(segments[0].confidence, Some(known.confidence));
        assert_eq!(segments[0].uncertain_word.as_deref(), Some("Bergmann"));
        assert_eq!(segments[0].uncertain_start, Some(4));
        // A line the worker never saw keeps what it came with.
        assert_eq!(segments[1].confidence, Some(0.7));
        assert!(segments[1].uncertain_word.is_none());
    }

    #[test]
    fn a_live_uncertain_word_is_dropped_when_the_text_changed() {
        let known = summarize(&[t(" met", 0.9), t(" Bergmann", 0.1)], "met Bergmann").unwrap();
        live_record(1.0, &known);
        let mut segments = vec![segment(1.0, "met someone else")];
        live_apply(&mut segments);
        assert!(segments[0].uncertain_word.is_none());
        assert!(segments[0].confidence.is_some());
    }
}
