//! How sure an engine was of a transcript line, from its OWN word-piece probabilities (Parakeet's
//! softmax over its vocabulary). Nothing here estimates or invents a value: an engine that gives
//! no probabilities gives `None`.
//!
//! Pure functions copied from the Tauri crate's `audio/transcription/confidence.rs` (`summarize`
//! and its helpers, unchanged); the Tauri copy also carries the live-recording hand-off and
//! `apply_to`, which stay there. Fold the two together when the Whisper engine moves in.

use crate::sessions::confidence::is_low_confidence;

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
