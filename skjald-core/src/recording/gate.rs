//! "Nothing is persisted until they agree."
//!
//! Where every participant must agree before a recording is kept (Germany, `strict`), the
//! recording still starts the moment Record is pressed: the announcement card is shown over a
//! running capture. The gate makes sure that capture is only *in memory* until the person
//! confirms:
//!
//! * `Held`      - chunks are buffered here instead of reaching the file writer. Capped at
//!                 [`HOLD_CAP_SECONDS`]; past the cap the buffer is dropped (`Overflowed`) and
//!                 nothing further is kept.
//! * `Released`  - consent given: the buffer is flushed, in order, and every later chunk passes
//!                 straight through.
//! * `Discarded` - the take was thrown away (or the cap was hit): the buffer is dropped and all
//!                 further chunks are dropped.
//!
//! A pure state machine (no I/O), generic over the chunk type so the Tauri app (its own
//! `AudioChunk`) and the native app (16 kHz PCM) share the one rule. A recording that never
//! armed a hold has no gate at all and behaves exactly as before.

use serde::Serialize;

/// The mixed recording path of the Tauri app is mono at 48 kHz.
pub const DEFAULT_SAMPLE_RATE: usize = 48_000;

/// How long audio may be held in memory awaiting consent: 10 minutes (about 115 MB of `f32`
/// samples at 48 kHz).
pub const HOLD_CAP_SECONDS: f64 = 600.0;

/// What the gate needs to know about a chunk.
pub trait HeldChunk {
    fn sample_count(&self) -> usize;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HoldState {
    Held,
    Released,
    Discarded,
    /// The cap was reached: same as `Discarded`, but not by the user's choice.
    Overflowed,
}

/// What the accumulation task must do with the chunk it offered.
#[derive(Debug)]
pub enum Offer<C> {
    /// Consent given: write it.
    Pass(C),
    /// Held in memory; write nothing.
    Kept,
    /// Thrown away.
    Dropped,
    /// This chunk crossed the cap: the buffer was dropped. Reported once.
    Overflow,
}

pub struct PersistenceGate<C> {
    state: HoldState,
    buffer: Vec<C>,
    buffered_samples: usize,
    cap_samples: usize,
    sample_rate: usize,
}

impl<C: HeldChunk> PersistenceGate<C> {
    /// A gate that starts held, counting seconds at the Tauri recording path's 48 kHz.
    pub fn held(cap_seconds: f64) -> Self {
        Self::held_at(cap_seconds, DEFAULT_SAMPLE_RATE)
    }

    /// A gate that starts held, counting seconds at `sample_rate`.
    pub fn held_at(cap_seconds: f64, sample_rate: usize) -> Self {
        Self {
            state: HoldState::Held,
            buffer: Vec::new(),
            buffered_samples: 0,
            cap_samples: (cap_seconds.max(0.0) * sample_rate as f64) as usize,
            sample_rate,
        }
    }

    pub fn state(&self) -> HoldState {
        self.state
    }

    pub fn buffered_seconds(&self) -> f64 {
        self.buffered_samples as f64 / self.sample_rate as f64
    }

    pub fn cap_seconds(&self) -> f64 {
        self.cap_samples as f64 / self.sample_rate as f64
    }

    pub fn offer(&mut self, chunk: C) -> Offer<C> {
        match self.state {
            HoldState::Released => Offer::Pass(chunk),
            HoldState::Discarded | HoldState::Overflowed => Offer::Dropped,
            HoldState::Held => {
                if self.buffered_samples + chunk.sample_count() > self.cap_samples {
                    self.drop_buffer();
                    self.state = HoldState::Overflowed;
                    Offer::Overflow
                } else {
                    self.buffered_samples += chunk.sample_count();
                    self.buffer.push(chunk);
                    Offer::Kept
                }
            }
        }
    }

    /// Consent given: the buffered chunks, oldest first, to be written before any later chunk.
    /// Empty unless the gate was `Held`.
    pub fn release(&mut self) -> Vec<C> {
        if self.state != HoldState::Held {
            return Vec::new();
        }
        self.state = HoldState::Released;
        self.buffered_samples = 0;
        std::mem::take(&mut self.buffer)
    }

    /// The take is thrown away. A gate that was already released stays released (what was
    /// written is the caller's to delete).
    pub fn discard(&mut self) {
        if self.state == HoldState::Held {
            self.drop_buffer();
            self.state = HoldState::Discarded;
        }
    }

    fn drop_buffer(&mut self) {
        self.buffer = Vec::new(); // frees the allocation, not just the length
        self.buffered_samples = 0;
    }
}

/// A snapshot for `recording_persistence_state`.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HoldStatus {
    /// True while audio is being held in memory.
    pub held: bool,
    pub state: HoldState,
    pub buffered_seconds: f64,
    pub cap_seconds: f64,
}

impl HoldStatus {
    /// What a recording with no gate reports: not held, released.
    pub fn none() -> Self {
        HoldStatus { held: false, state: HoldState::Released, buffered_seconds: 0.0, cap_seconds: HOLD_CAP_SECONDS }
    }

    pub fn of<C: HeldChunk>(gate: &PersistenceGate<C>) -> Self {
        HoldStatus {
            held: gate.state() == HoldState::Held,
            state: gate.state(),
            buffered_seconds: gate.buffered_seconds(),
            cap_seconds: gate.cap_seconds(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Chunk {
        id: u64,
        samples: usize,
    }
    impl HeldChunk for Chunk {
        fn sample_count(&self) -> usize {
            self.samples
        }
    }
    fn chunk(id: u64, samples: usize) -> Chunk {
        Chunk { id, samples }
    }

    #[test]
    fn holds_and_writes_nothing_until_released() {
        let mut g = PersistenceGate::held(10.0);
        assert!(matches!(g.offer(chunk(1, 48_000)), Offer::Kept));
        assert!(matches!(g.offer(chunk(2, 48_000)), Offer::Kept));
        assert_eq!(g.state(), HoldState::Held);
        assert!((g.buffered_seconds() - 2.0).abs() < 1e-9);
    }

    #[test]
    fn seconds_follow_the_sample_rate() {
        let mut g = PersistenceGate::held_at(10.0, 16_000);
        g.offer(chunk(1, 32_000));
        assert!((g.buffered_seconds() - 2.0).abs() < 1e-9);
        assert!((g.cap_seconds() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn release_returns_the_buffer_in_order_then_passes_through() {
        let mut g = PersistenceGate::held(10.0);
        g.offer(chunk(1, 100));
        g.offer(chunk(2, 100));
        let flushed: Vec<u64> = g.release().iter().map(|c| c.id).collect();
        assert_eq!(flushed, vec![1, 2]);
        assert_eq!(g.state(), HoldState::Released);
        assert!(matches!(g.offer(chunk(3, 100)), Offer::Pass(c) if c.id == 3));
        assert_eq!(g.buffered_seconds(), 0.0);
        assert!(g.release().is_empty(), "a second release has nothing to flush");
    }

    #[test]
    fn discard_drops_the_buffer_and_everything_after() {
        let mut g = PersistenceGate::held(10.0);
        g.offer(chunk(1, 48_000));
        g.discard();
        assert_eq!(g.state(), HoldState::Discarded);
        assert_eq!(g.buffered_seconds(), 0.0);
        assert!(matches!(g.offer(chunk(2, 48_000)), Offer::Dropped));
        assert!(g.release().is_empty(), "a discarded take cannot be released");
        assert_eq!(g.state(), HoldState::Discarded);
    }

    #[test]
    fn crossing_the_cap_drops_the_buffer_and_reports_once() {
        let mut g = PersistenceGate::held(2.0); // 96 000 samples
        assert!(matches!(g.offer(chunk(1, 48_000)), Offer::Kept));
        assert!(matches!(g.offer(chunk(2, 48_000)), Offer::Kept));
        assert!(matches!(g.offer(chunk(3, 1)), Offer::Overflow));
        assert_eq!(g.state(), HoldState::Overflowed);
        assert_eq!(g.buffered_seconds(), 0.0);
        assert!(matches!(g.offer(chunk(4, 1)), Offer::Dropped));
        assert!(g.release().is_empty());
    }

    #[test]
    fn discard_after_release_does_not_revoke_it() {
        let mut g: PersistenceGate<Chunk> = PersistenceGate::held(10.0);
        g.release();
        g.discard();
        assert_eq!(g.state(), HoldState::Released);
    }

    #[test]
    fn no_gate_reports_released_and_not_held() {
        let s = HoldStatus::none();
        assert!(!s.held);
        assert_eq!(s.state, HoldState::Released);
    }
}
