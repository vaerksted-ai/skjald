//! Cuts a live 16 kHz mono stream into utterances for the transcriber.
//!
//! The Tauri app runs Silero VAD (`audio/vad.rs`) in front of Whisper; so does this, when the core
//! is built with the `vad` feature (the iOS library is). Silero decides what is speech; this file
//! only turns its transitions into utterances (a pause of 700 ms live, 2 s for a file, ends one; a
//! monologue is cut at 25 s) and keeps the same lead-in and minimum length as the gate.
//!
//! The fallback is a plain energy gate: a frame is speech when its RMS is above a threshold; an
//! utterance ends after `END_SILENCE_FRAMES` of quiet, or at `MAX_SECONDS`. It is used when the
//! feature is off, when the model cannot be created, when `SKJALD_VAD=energy` is set (to compare),
//! and from the moment Silero fails mid-take: the take then carries on with the gate rather than
//! stop hearing. Callers use [`Segmenter`] and never know which one is running; [`Segmenter::backend`]
//! says, for logs and for the measurement test.

pub const SAMPLE_RATE: usize = 16_000;
const FRAME: usize = SAMPLE_RATE / 50; // 20 ms
const SPEECH_RMS: f32 = 0.012;
const END_SILENCE_FRAMES: usize = 35; // 700 ms
const LEAD_IN_FRAMES: usize = 10; // 200 ms
const MIN_SECONDS: f64 = 0.4;
const MAX_SECONDS: f64 = 25.0;

/// Which detector is cutting the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Silero,
    Energy,
}

#[cfg(feature = "vad")]
mod silero_track {
    //! Silero VAD through the `silero` crate (ONNX Runtime). One session per stream.

    use super::{Utterance, MIN_SECONDS, SAMPLE_RATE};
    use silero::{VadConfig, VadSession, VadTransition};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::time::Duration;

    /// Quiet audio kept in the session buffer; older silence is dropped (an hour of silence would
    /// otherwise be an hour of samples in memory).
    const TRIM_EVERY_SAMPLES: usize = SAMPLE_RATE * 10;

    pub struct SileroTrack {
        session: VadSession,
        max_samples: usize,
        /// Start of the speech in progress, in ms of stream time.
        speech_start_ms: Option<usize>,
        /// Samples of the speech in progress already handed out because it ran past the cap.
        emitted: usize,
        since_trim: usize,
    }

    impl SileroTrack {
        pub fn new(redemption_ms: u64, max_seconds: f64) -> Option<Self> {
            let config = VadConfig {
                positive_speech_threshold: 0.5,
                negative_speech_threshold: 0.35,
                pre_speech_pad: Duration::from_millis(300),
                post_speech_pad: Duration::from_millis(200),
                redemption_time: Duration::from_millis(redemption_ms),
                sample_rate: SAMPLE_RATE,
                min_speech_time: Duration::from_millis(250),
            };
            match VadSession::new(config) {
                Ok(session) => Some(SileroTrack {
                    session,
                    max_samples: (max_seconds * SAMPLE_RATE as f64) as usize,
                    speech_start_ms: None,
                    emitted: 0,
                    since_trim: 0,
                }),
                Err(e) => {
                    log::warn!("Silero VAD could not start, using the energy gate: {e}");
                    None
                }
            }
        }

        fn utterance(start_ms: usize, skip: usize, samples: &[f32]) -> Option<Utterance> {
            let rest = samples.get(skip..)?;
            let start = start_ms as f64 / 1000.0 + skip as f64 / SAMPLE_RATE as f64;
            let u = Utterance { start, samples: rest.to_vec() };
            (u.duration() >= MIN_SECONDS).then_some(u)
        }

        /// Err means the session is unusable (an error or a panic inside it); the caller drops it.
        pub fn feed(&mut self, samples: &[f32], out: &mut Vec<Utterance>) -> Result<(), String> {
            let clamped: Vec<f32> = samples.iter().map(|s| s.clamp(-1.0, 1.0)).collect();
            let result = catch_unwind(AssertUnwindSafe(|| -> Result<(), String> {
                let transitions = self.session.process(&clamped).map_err(|e| e.to_string())?;
                for t in transitions {
                    match t {
                        VadTransition::SpeechStart { timestamp_ms } => {
                            self.speech_start_ms = Some(timestamp_ms);
                            self.emitted = 0;
                        }
                        VadTransition::SpeechEnd { start_timestamp_ms, samples, .. } => {
                            out.extend(Self::utterance(start_timestamp_ms, self.emitted, &samples));
                            self.speech_start_ms = None;
                            self.emitted = 0;
                        }
                    }
                }
                if let (true, Some(start)) = (self.session.is_speaking(), self.speech_start_ms) {
                    let current = self.session.get_current_speech();
                    if current.len().saturating_sub(self.emitted) >= self.max_samples {
                        out.extend(Self::utterance(start, self.emitted, current));
                        self.emitted = current.len();
                    }
                }
                self.since_trim += clamped.len();
                if self.speech_start_ms.is_none() && self.since_trim >= TRIM_EVERY_SAMPLES {
                    self.since_trim = 0;
                    // `trim_start_silence` subtracts the pad from the session time: not before there is that much.
                    if self.session.session_time() > Duration::from_secs(2) {
                        self.session.trim_start_silence();
                    }
                }
                Ok(())
            }));
            match result {
                Ok(r) => r,
                Err(_) => Err("the voice detector panicked".to_string()),
            }
        }

        /// The recording ended: speech still going is an utterance.
        pub fn finish(&mut self, out: &mut Vec<Utterance>) {
            let (Some(start), true) = (self.speech_start_ms.take(), self.session.is_speaking()) else { return };
            let current = catch_unwind(AssertUnwindSafe(|| self.session.get_current_speech().to_vec())).unwrap_or_default();
            out.extend(Self::utterance(start, self.emitted, &current));
            self.emitted = 0;
        }
    }
}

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
    #[cfg(feature = "vad")]
    silero: Option<silero_track::SileroTrack>,
    /// Samples Silero has been fed, so the energy gate can pick up at the right stream position if
    /// Silero fails mid-take.
    #[cfg(feature = "vad")]
    silero_fed: usize,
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
    /// The live setting: a 700 ms pause ends an utterance, at most 25 s long. Silero when it is
    /// built in and starts, else the energy gate.
    pub fn new() -> Self {
        Self::with_limits(END_SILENCE_FRAMES, MAX_SECONDS, true)
    }

    /// The same, always on the energy gate (the fallback, and what Silero is measured against).
    pub fn energy() -> Self {
        Self::with_limits(END_SILENCE_FRAMES, MAX_SECONDS, false)
    }

    /// The energy gate for a whole file.
    pub fn energy_for_file() -> Self {
        Self::with_limits(100, 600.0, false)
    }

    /// Which detector is running now.
    pub fn backend(&self) -> Backend {
        #[cfg(feature = "vad")]
        if self.silero.is_some() {
            return Backend::Silero;
        }
        Backend::Energy
    }

    /// For a whole file at once (import, transcribe again): there is no latency to keep, so a
    /// pause has to last 2 s before it ends an utterance (the Tauri app's VAD redemption time),
    /// which keeps sentences together; long stretches are cut later, at their quietest point.
    pub fn for_file() -> Self {
        Self::with_limits(100, 600.0, true)
    }

    fn with_limits(end_silence_frames: usize, max_seconds: f64, prefer_silero: bool) -> Self {
        #[cfg(feature = "vad")]
        let silero = (prefer_silero && !energy_forced_by_test() && std::env::var("SKJALD_VAD").map(|v| v != "energy").unwrap_or(true))
            .then(|| silero_track::SileroTrack::new(end_silence_frames as u64 * 20, max_seconds))
            .flatten();
        #[cfg(not(feature = "vad"))]
        let _ = prefer_silero;
        Segmenter {
            #[cfg(feature = "vad")]
            silero,
            #[cfg(feature = "vad")]
            silero_fed: 0,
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
        let mut out = Vec::new();
        #[cfg(feature = "vad")]
        if let Some(track) = self.silero.as_mut() {
            match track.feed(samples, &mut out) {
                Ok(()) => {
                    self.silero_fed += samples.len();
                    return out;
                }
                Err(e) => {
                    log::warn!("Silero VAD failed ({e}); carrying on with the energy gate");
                    self.silero = None;
                    self.frames_seen = self.silero_fed / FRAME;
                }
            }
        }
        self.pending.extend_from_slice(samples);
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
        #[cfg(feature = "vad")]
        if let Some(track) = self.silero.as_mut() {
            track.finish(&mut out);
            return out;
        }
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
        let mut s = Segmenter::energy();
        assert!(s.feed(&silence(5.0)).is_empty());
        assert!(s.finish().is_empty());
    }

    #[test]
    fn speech_followed_by_silence_is_one_utterance_with_its_start() {
        let mut s = Segmenter::energy();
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
        let mut s = Segmenter::energy();
        let mut audio = tone(1.0, 0.2);
        audio.extend(silence(1.2));
        audio.extend(tone(1.0, 0.2));
        audio.extend(silence(1.2));
        assert_eq!(s.feed(&audio).len(), 2);
    }

    #[test]
    fn a_short_pause_does_not_split() {
        let mut s = Segmenter::energy();
        let mut audio = tone(1.0, 0.2);
        audio.extend(silence(0.3));
        audio.extend(tone(1.0, 0.2));
        audio.extend(silence(1.2));
        assert_eq!(s.feed(&audio).len(), 1);
    }

    #[test]
    fn a_click_is_dropped() {
        let mut s = Segmenter::energy();
        let mut audio = tone(0.1, 0.5);
        audio.extend(silence(1.5));
        assert!(s.feed(&audio).is_empty());
    }

    #[test]
    fn a_long_monologue_is_cut_at_the_cap() {
        let mut s = Segmenter::energy();
        let out = s.feed(&tone(60.0, 0.2));
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|u| u.duration() <= MAX_SECONDS + 0.05));
        assert!(!s.finish().is_empty(), "the tail is flushed at the end");
    }

    #[test]
    fn what_is_being_said_when_the_recording_ends_is_kept() {
        let mut s = Segmenter::energy();
        assert!(s.feed(&tone(2.0, 0.2)).is_empty());
        let out = s.finish();
        assert_eq!(out.len(), 1);
        assert!(out[0].duration() >= 1.9);
    }
}

#[cfg(all(feature = "vad", test))]
fn energy_forced_by_test() -> bool {
    test_backend::energy_forced()
}

#[cfg(all(feature = "vad", not(test)))]
fn energy_forced_by_test() -> bool {
    false
}

/// Test-only control of which detector `Segmenter::new()` / `for_file()` pick when the `vad` feature
/// is on. Tests that feed synthetic tones need the energy gate (Silero rightly calls a tone
/// non-speech); the Silero measurements need the default. Both hold one lock so they never overlap,
/// and the override is process-wide because segmenting can run on a blocking thread.
#[cfg(test)]
pub(crate) mod test_backend {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, MutexGuard};

    static LOCK: Mutex<()> = Mutex::new(());
    static ENERGY: AtomicBool = AtomicBool::new(false);

    pub struct Guard(#[allow(dead_code)] MutexGuard<'static, ()>);

    impl Drop for Guard {
        fn drop(&mut self) {
            ENERGY.store(false, Ordering::SeqCst);
        }
    }

    /// Hold while a test needs the energy gate.
    pub fn force_energy() -> Guard {
        let g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        ENERGY.store(true, Ordering::SeqCst);
        Guard(g)
    }

    /// Hold while a test needs the default detector (Silero when built in).
    pub fn force_default() -> Guard {
        let g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        ENERGY.store(false, Ordering::SeqCst);
        Guard(g)
    }

    pub fn energy_forced() -> bool {
        ENERGY.load(Ordering::SeqCst)
    }
}
