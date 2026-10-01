//! "Nothing is persisted until they agree."
//!
//! Where every participant must agree before a recording is kept (Germany,
//! `strict`), the recording still starts the moment Record is pressed: the
//! announcement card is shown over a running capture. The gate makes sure that
//! capture is only *in memory* until the user confirms:
//!
//! * `Held`      - mixed audio chunks are buffered here instead of reaching the
//!                 incremental saver (which writes `.checkpoints/*.mp4`). Capped
//!                 at [`HOLD_CAP_SECONDS`]; past the cap the buffer is dropped
//!                 (`Overflowed`) and nothing further is kept.
//! * `Released`  - consent given: the buffer is flushed to the saver, in order,
//!                 and every later chunk passes straight through.
//! * `Discarded` - the take was thrown away (or the cap was hit): the buffer is
//!                 dropped and all further chunks are dropped.
//!
//! The gate is a pure state machine (no I/O) so it is unit-tested without audio
//! hardware. [`HoldHandle`] wires it to the recording saver. A recording that
//! never armed a hold has no gate at all and behaves exactly as before.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::Result;
use serde::Serialize;
use tokio::sync::Mutex as AsyncMutex;

use super::recording_state::AudioChunk;

/// The mixed recording path is mono at 48 kHz (see `RecordingSaver`).
const SAMPLE_RATE: usize = 48_000;

/// How long audio may be held in memory awaiting consent: 10 minutes is about
/// 115 MB of `f32` samples.
pub const HOLD_CAP_SECONDS: f64 = 600.0;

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
pub enum Offer {
    /// Consent given: write it.
    Pass(AudioChunk),
    /// Held in memory; write nothing.
    Kept,
    /// Thrown away.
    Dropped,
    /// This chunk crossed the cap: the buffer was dropped. Reported once.
    Overflow,
}

pub struct PersistenceGate {
    state: HoldState,
    buffer: Vec<AudioChunk>,
    buffered_samples: usize,
    cap_samples: usize,
}

impl PersistenceGate {
    pub fn held(cap_seconds: f64) -> Self {
        Self {
            state: HoldState::Held,
            buffer: Vec::new(),
            buffered_samples: 0,
            cap_samples: (cap_seconds.max(0.0) * SAMPLE_RATE as f64) as usize,
        }
    }

    pub fn state(&self) -> HoldState {
        self.state
    }

    pub fn buffered_seconds(&self) -> f64 {
        self.buffered_samples as f64 / SAMPLE_RATE as f64
    }

    pub fn cap_seconds(&self) -> f64 {
        self.cap_samples as f64 / SAMPLE_RATE as f64
    }

    pub fn offer(&mut self, chunk: AudioChunk) -> Offer {
        match self.state {
            HoldState::Released => Offer::Pass(chunk),
            HoldState::Discarded | HoldState::Overflowed => Offer::Dropped,
            HoldState::Held => {
                if self.buffered_samples + chunk.data.len() > self.cap_samples {
                    self.drop_buffer();
                    self.state = HoldState::Overflowed;
                    Offer::Overflow
                } else {
                    self.buffered_samples += chunk.data.len();
                    self.buffer.push(chunk);
                    Offer::Kept
                }
            }
        }
    }

    /// Consent given: the buffered chunks, oldest first, to be written before any
    /// later chunk. Empty unless the gate was `Held`.
    pub fn release(&mut self) -> Vec<AudioChunk> {
        if self.state != HoldState::Held {
            return Vec::new();
        }
        self.state = HoldState::Released;
        self.buffered_samples = 0;
        std::mem::take(&mut self.buffer)
    }

    /// The take is thrown away. A gate that was already released stays released
    /// (what was written is the caller's to delete).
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

/// Where released chunks go: the incremental saver in production.
pub trait ChunkSink {
    fn write_chunk(&mut self, chunk: AudioChunk) -> Result<()>;
}

impl ChunkSink for super::incremental_saver::IncrementalAudioSaver {
    fn write_chunk(&mut self, chunk: AudioChunk) -> Result<()> {
        self.add_chunk(chunk)
    }
}

/// For a hold released when no audio is being saved (auto-save off): the held
/// chunks are simply dropped.
pub struct NoSink;

impl ChunkSink for NoSink {
    fn write_chunk(&mut self, _chunk: AudioChunk) -> Result<()> {
        Ok(())
    }
}

/// Shared by the recording saver's accumulation task and the commands.
#[derive(Clone)]
pub struct HoldHandle {
    pub(crate) gate: Arc<AsyncMutex<PersistenceGate>>,
    /// Set (once) when the cap is hit, so the event is emitted a single time.
    pub(crate) overflow_reported: Arc<AtomicBool>,
}

impl HoldHandle {
    pub fn new(cap_seconds: f64) -> Self {
        Self {
            gate: Arc::new(AsyncMutex::new(PersistenceGate::held(cap_seconds))),
            overflow_reported: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn status(&self) -> HoldStatus {
        let g = self.gate.lock().await;
        HoldStatus {
            held: g.state() == HoldState::Held,
            state: g.state(),
            buffered_seconds: g.buffered_seconds(),
            cap_seconds: g.cap_seconds(),
        }
    }

    /// True the first time it is called after an overflow.
    pub(crate) fn take_overflow_report(&self) -> bool {
        !self.overflow_reported.swap(true, Ordering::SeqCst)
    }

    /// Flushes the held chunks into `sink`, oldest first, while holding the gate,
    /// so the accumulation task cannot slip a newer chunk in ahead of them. Lock
    /// order is gate, then sink - the same as the accumulation task's. Every chunk
    /// is tried; the first error is returned after the last.
    pub async fn release_into<S: ChunkSink>(&self, sink: &AsyncMutex<S>) -> Result<usize> {
        let mut gate = self.gate.lock().await;
        let chunks = gate.release();
        let n = chunks.len();
        let mut sink = sink.lock().await;
        let mut first_error = None;
        for chunk in chunks {
            if let Err(e) = sink.write_chunk(chunk) {
                first_error.get_or_insert(e);
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(n),
        }
    }

    pub async fn discard(&self) {
        self.gate.lock().await.discard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::recording_state::DeviceType;

    fn chunk(id: u64, samples: usize) -> AudioChunk {
        AudioChunk {
            data: vec![0.1; samples],
            sample_rate: 48_000,
            timestamp: 0.0,
            chunk_id: id,
            device_type: DeviceType::Microphone,
        }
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
    fn release_returns_the_buffer_in_order_then_passes_through() {
        let mut g = PersistenceGate::held(10.0);
        g.offer(chunk(1, 100));
        g.offer(chunk(2, 100));
        let flushed: Vec<u64> = g.release().iter().map(|c| c.chunk_id).collect();
        assert_eq!(flushed, vec![1, 2]);
        assert_eq!(g.state(), HoldState::Released);
        assert!(matches!(g.offer(chunk(3, 100)), Offer::Pass(c) if c.chunk_id == 3));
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
        let mut g = PersistenceGate::held(10.0);
        g.release();
        g.discard();
        assert_eq!(g.state(), HoldState::Released);
    }

    struct FailingSink {
        seen: Vec<u64>,
    }
    impl ChunkSink for FailingSink {
        fn write_chunk(&mut self, c: AudioChunk) -> Result<()> {
            self.seen.push(c.chunk_id);
            if c.chunk_id == 2 {
                anyhow::bail!("disk full")
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn handle_flushes_in_order_under_the_gate_and_keeps_going_after_an_error() {
        let handle = HoldHandle::new(10.0);
        {
            let mut g = handle.gate.lock().await;
            g.offer(chunk(1, 10));
            g.offer(chunk(2, 10));
            g.offer(chunk(3, 10));
        }
        let sink = AsyncMutex::new(FailingSink { seen: Vec::new() });
        let result = handle.release_into(&sink).await;
        assert!(result.is_err());
        assert_eq!(sink.lock().await.seen, vec![1, 2, 3]);
        assert_eq!(handle.status().await.state, HoldState::Released);
        assert!(!handle.status().await.held);
    }

    #[tokio::test]
    async fn overflow_is_reported_a_single_time() {
        let handle = HoldHandle::new(1.0);
        assert!(handle.take_overflow_report());
        assert!(!handle.take_overflow_report());
    }
}
