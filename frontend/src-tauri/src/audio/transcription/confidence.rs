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

// `LOW_CONFIDENCE_BELOW`, `is_low_confidence` and `range_matches` moved to `skjald-core`
// (the session screen reads them); re-exported so this module's path is unchanged.
pub use skjald_core::sessions::confidence::{is_low_confidence, range_matches, LOW_CONFIDENCE_BELOW};

// The scored-token types and `summarize` moved to `skjald_core::whisper::confidence` (the native
// app scores lines the same way); re-exported so this module's path is unchanged.
pub use skjald_core::whisper::confidence::{summarize, LineConfidence, ScoredToken, UncertainWord};

/// Copies a [`LineConfidence`] onto a segment about to be stored. (An inherent method before the
/// type moved to the core.)
pub trait ApplyConfidence {
    fn apply_to(&self, segment: &mut TranscriptSegment);
}

impl ApplyConfidence for LineConfidence {
    fn apply_to(&self, segment: &mut TranscriptSegment) {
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
