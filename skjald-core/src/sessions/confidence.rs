//! How sure the engine was of a line: the threshold and the two pure helpers the session screen
//! needs. The engine-side aggregation stays in the Tauri crate (`audio::transcription::confidence`).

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

/// `lowConfidence`: a known confidence under the threshold. A missing confidence is
/// never low (nothing is known, so nothing is claimed).
pub fn is_low_confidence(confidence: Option<f32>) -> bool {
    confidence.is_some_and(|c| c < LOW_CONFIDENCE_BELOW)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_low_confidence_counts() {
        assert!(is_low_confidence(Some(0.49)));
        assert!(!is_low_confidence(Some(0.5)));
        assert!(!is_low_confidence(None));
    }

    #[test]
    fn a_range_must_hold_the_word() {
        assert!(range_matches("På Bjørn", "Bjørn", 3, 8));
        assert!(!range_matches("På Bjørn", "Bjorn", 3, 8));
        assert!(!range_matches("På Bjørn", "Bjørn", 2, 7));
    }
}
