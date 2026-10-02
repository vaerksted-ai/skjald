//! Cuts a live 16 kHz mono stream into utterances for the transcriber.
//!
//! The Tauri app runs Silero VAD (`audio/vad.rs`) in front of Whisper. The native engine has no
//! ONNX runtime in the core, so this is a plain energy gate: a frame is speech when its RMS is
//! above a threshold; an utterance ends after `END_SILENCE_FRAMES` of quiet, or at `MAX_SECONDS`.
//! Utterances shorter than `MIN_SECONDS` are dropped as clicks and breaths. A little lead-in is
//! kept so the first syllable is not clipped. The thresholds are guesses until measured on a
//! device; swapping this for Silero changes nothing outside this file.

pub const SAMPLE_RATE: usize = 16_000;
const FRAME: usize = SAMPLE_RATE / 50; // 20 ms
const SPEECH_RMS: f32 = 0.012;
const END_SILENCE_FRAMES: usize = 35; // 700 ms
const LEAD_IN_FRAMES: usize = 10; // 200 ms
const MIN_SECONDS: f64 = 0.4;
const MAX_SECONDS: f64 = 25.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Utterance {
    /// Seconds from the first sample fed in.
    pub start: f64,
    pub samples: Vec<f32>,
}

impl Utterance {
    pub fn duration(&self) -> f64 {
        self.samples.len() as f64 / SAMPLE_RATE as f64
    }
}

pub struct Segmenter {
    /// Quiet frames that end an utterance.
    end_silence_frames: usize,
    /// An utterance is cut here even if the speaker never paused.
    max_seconds: f64,
    /// Samples not yet forming a whole frame.
    pending: Vec<f32>,
    /// Frames seen so far (the stream position).
    frames_seen: usize,
    /// Quiet frames just before speech, kept as lead-in.
    lead: std::collections::VecDeque<Vec<f32>>,
    current: Option<Current>,
}

struct Current {
    start_frame: usize,
    samples: Vec<f32>,
    quiet_run: usize,
}

fn rms(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt()
}

impl Default for Segmenter {
    fn default() -> Self {
        Self::new()
    }
}

impl Segmenter {
    /// The live setting: a 700 ms pause ends an utterance, at most 25 s long.
    pub fn new() -> Self {
        Self::with_limits(END_SILENCE_FRAMES, MAX_SECONDS)
    }

    /// For a whole file at once (import, transcribe again): there is no latency to keep, so a
    /// pause has to last 2 s before it ends an utterance (the Tauri app's VAD redemption time),
    /// which keeps sentences together; long stretches are cut later, at their quietest point.
    pub fn for_file() -> Self {
        Self::with_limits(100, 600.0)
    }

    fn with_limits(end_silence_frames: usize, max_seconds: f64) -> Self {
        Segmenter {
            end_silence_frames,
            max_seconds,
            pending: Vec::new(),
            frames_seen: 0,
            lead: Default::default(),
            current: None,
        }
    }

    /// Feeds audio; returns the utterances that ended.
    pub fn feed(&mut self, samples: &[f32]) -> Vec<Utterance> {
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        while self.pending.len() >= FRAME {
            let frame: Vec<f32> = self.pending.drain(..FRAME).collect();
            self.frame(frame, &mut out);
            self.frames_seen += 1;
        }
        out
    }

    /// The recording ended: whatever is being spoken is an utterance.
    pub fn finish(&mut self) -> Vec<Utterance> {
        let mut out = Vec::new();
        if !self.pending.is_empty() {
            let rest = std::mem::take(&mut self.pending);
            if let Some(cur) = self.current.as_mut() {
                cur.samples.extend_from_slice(&rest);
            }
        }
        self.close(&mut out);
        out
    }

    fn frame(&mut self, frame: Vec<f32>, out: &mut Vec<Utterance>) {
        let speech = rms(&frame) >= SPEECH_RMS;
        match (&mut self.current, speech) {
            (None, true) => {
                let mut samples: Vec<f32> = self.lead.iter().flatten().copied().collect();
                let lead_frames = self.lead.len();
                self.lead.clear();
                samples.extend_from_slice(&frame);
                self.current = Some(Current {
                    start_frame: self.frames_seen - lead_frames,
                    samples,
                    quiet_run: 0,
                });
            }
            (None, false) => {
                self.lead.push_back(frame);
                if self.lead.len() > LEAD_IN_FRAMES {
                    self.lead.pop_front();
                }
            }
            (Some(cur), speech) => {
                cur.samples.extend_from_slice(&frame);
                cur.quiet_run = if speech { 0 } else { cur.quiet_run + 1 };
                let too_long = cur.samples.len() as f64 / SAMPLE_RATE as f64 >= self.max_seconds;
                if cur.quiet_run >= self.end_silence_frames || too_long {
                    self.close(out);
                }
            }
        }
    }

    fn close(&mut self, out: &mut Vec<Utterance>) {
        let Some(cur) = self.current.take() else { return };
        let mut samples = cur.samples;
        // Trim the trailing quiet we waited out, keeping a short tail.
        let keep_tail = FRAME * 5;
        let trailing = cur.quiet_run * FRAME;
        if trailing > keep_tail && samples.len() > trailing - keep_tail {
            samples.truncate(samples.len() - (trailing - keep_tail));
        }
        let utterance = Utterance { start: cur.start_frame as f64 * FRAME as f64 / SAMPLE_RATE as f64, samples };
        if utterance.duration() >= MIN_SECONDS {
            out.push(utterance);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f64, amp: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f64) as usize)
            .map(|i| amp * (i as f32 * 0.3).sin())
            .collect()
    }
    fn silence(seconds: f64) -> Vec<f32> {
        vec![0.0; (seconds * SAMPLE_RATE as f64) as usize]
    }

    #[test]
    fn silence_makes_nothing() {
        let mut s = Segmenter::new();
        assert!(s.feed(&silence(5.0)).is_empty());
        assert!(s.finish().is_empty());
    }

    #[test]
    fn speech_followed_by_silence_is_one_utterance_with_its_start() {
        let mut s = Segmenter::new();
        let mut audio = silence(1.0);
        audio.extend(tone(2.0, 0.2));
        audio.extend(silence(1.5));
        let out = s.feed(&audio);
        assert_eq!(out.len(), 1);
        // 1 s of silence, minus the 200 ms lead-in.
        assert!((out[0].start - 0.8).abs() < 0.03, "start {}", out[0].start);
        assert!(out[0].duration() > 2.0 && out[0].duration() < 2.6, "duration {}", out[0].duration());
    }

    #[test]
    fn two_phrases_apart_are_two_utterances() {
        let mut s = Segmenter::new();
        let mut audio = tone(1.0, 0.2);
        audio.extend(silence(1.2));
        audio.extend(tone(1.0, 0.2));
        audio.extend(silence(1.2));
        assert_eq!(s.feed(&audio).len(), 2);
    }

    #[test]
    fn a_short_pause_does_not_split() {
        let mut s = Segmenter::new();
        let mut audio = tone(1.0, 0.2);
        audio.extend(silence(0.3));
        audio.extend(tone(1.0, 0.2));
        audio.extend(silence(1.2));
        assert_eq!(s.feed(&audio).len(), 1);
    }

    #[test]
    fn a_click_is_dropped() {
        let mut s = Segmenter::new();
        let mut audio = tone(0.1, 0.5);
        audio.extend(silence(1.5));
        assert!(s.feed(&audio).is_empty());
    }

    #[test]
    fn a_long_monologue_is_cut_at_the_cap() {
        let mut s = Segmenter::new();
        let out = s.feed(&tone(60.0, 0.2));
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|u| u.duration() <= MAX_SECONDS + 0.05));
        assert!(!s.finish().is_empty(), "the tail is flushed at the end");
    }

    #[test]
    fn what_is_being_said_when_the_recording_ends_is_kept() {
        let mut s = Segmenter::new();
        assert!(s.feed(&tone(2.0, 0.2)).is_empty());
        let out = s.finish();
        assert_eq!(out.len(), 1);
        assert!(out[0].duration() >= 1.9);
    }
}
