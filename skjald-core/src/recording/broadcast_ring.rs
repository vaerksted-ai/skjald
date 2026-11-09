//! The hand-off from the ReplayKit broadcast extension to the app: a ring buffer in one file of
//! the App Group container (docs/IOS_SYSTEM_AUDIO.md).
//!
//! The extension (`SkjaldBroadcast`, gen/apple) is the only writer of audio; it appends
//! 16 kHz mono signed 16-bit little-endian PCM from the other apps' audio (`.audioApp`). The app
//! reads it here and feeds it to the recording pipeline as the "system" stream. The app never
//! writes audio; its only write is the `stop requested` flag, which asks the extension to end
//! the broadcast.
//!
//! Layout, all little-endian, header 64 bytes then `capacity` samples of `i16`:
//!
//! | offset | type | field |
//! |---|---|---|
//! | 0 | u32 | magic `SKBR` (0x52424B53) |
//! | 4 | u32 | version (1) |
//! | 8 | u32 | sample rate (16000) |
//! | 12 | u32 | capacity in samples |
//! | 16 | u64 | `write_index`: samples written since this broadcast began, never wraps |
//! | 24 | u64 | heartbeat: unix milliseconds of the extension's last write |
//! | 32 | u32 | state: 0 idle, 1 live, 2 stopped, 3 failed |
//! | 36 | u32 | flags: bit 0 = stop requested (written by the app) |
//! | 40 | u64 | session id: random per broadcast; a change means "start over" |
//! | 48 | 16 B | reserved |
//!
//! Sample `n` lives at data offset `(n % capacity) * 2`. The writer writes samples first, then
//! `write_index`, so a reader that sees an index sees the samples under it. A reader copies
//! samples and then re-reads the index: if the writer lapped it in between, the copy is
//! discarded and counted as lost. There is no lock; the extension must never block on the app.
//!
//! **The capture gate.** The extension runs whenever the person starts a broadcast, including
//! from Control Centre before any consent is given, so it must not write audio on its own say.
//! It writes samples only while a second file in the container, the *gate*
//! (`broadcast-recording.gate`), is open: 12 bytes, magic `SKGT` then the unix milliseconds the
//! app last stamped it, little-endian. The app stamps it about once a second while (and only
//! while) its recording is past consent and the persistence hold is released, and deletes it at
//! stop. The extension counts a gate older than [`GATE_STALE_MS`] as closed, so an app that was
//! killed or crashed stops the writing within seconds. A separate file (not a header flag)
//! because the extension truncates and recreates the ring at every broadcast start, which would
//! wipe a flag the app had already set. Closed means: the extension drops the samples, keeps
//! the heartbeat, and writes nothing else.
//!
//! The Swift writer is `gen/apple/SkjaldBroadcast/BroadcastRingWriter.swift`. Keep both in step;
//! `scripts/test-broadcast-ring.sh` writes a ring with the Swift code and reads it with this.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

pub const MAGIC: u32 = 0x5242_4B53;
pub const VERSION: u32 = 1;
pub const SAMPLE_RATE: u32 = 16_000;
pub const HEADER_LEN: u64 = 64;
/// Sixty seconds. The app polls ten times a second; this is slack for a suspended app.
pub const DEFAULT_CAPACITY: u32 = SAMPLE_RATE * 60;
/// No heartbeat for this long and the broadcast counts as gone, whatever `state` says
/// (the extension was killed for memory and wrote no goodbye).
pub const STALE_AFTER_MS: u64 = 3_000;

/// File name of the capture gate, next to the ring in the App Group container.
pub const GATE_FILE_NAME: &str = "broadcast-recording.gate";
pub const GATE_MAGIC: &[u8; 4] = b"SKGT";
/// A gate not stamped for this long is closed (the app is gone).
pub const GATE_STALE_MS: u64 = 5_000;

const OFF_CAPACITY: u64 = 12;
const OFF_WRITE_INDEX: u64 = 16;
const OFF_HEARTBEAT: u64 = 24;
const OFF_STATE: u64 = 32;
const OFF_FLAGS: u64 = 36;
const OFF_SESSION: u64 = 40;

pub const FLAG_STOP_REQUESTED: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastState {
    Idle,
    Live,
    Stopped,
    Failed,
}

impl BroadcastState {
    fn from_raw(v: u32) -> Self {
        match v {
            1 => Self::Live,
            2 => Self::Stopped,
            3 => Self::Failed,
            _ => Self::Idle,
        }
    }
    fn raw(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Live => 1,
            Self::Stopped => 2,
            Self::Failed => 3,
        }
    }
}

/// What one poll found.
#[derive(Debug, Clone, PartialEq)]
pub enum Poll {
    /// Nothing new: no broadcast, or no audio since the last poll.
    Idle,
    /// New samples, as `f32` in -1..1. `lost` counts samples the writer overwrote before they
    /// were read (the app was suspended); zero in normal running.
    Samples { samples: Vec<f32>, lost: u64 },
}

/// A header snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub sample_rate: u32,
    pub capacity: u32,
    pub write_index: u64,
    pub heartbeat_ms: u64,
    pub state: BroadcastState,
    pub flags: u32,
    pub session: u64,
}

impl Header {
    /// A broadcast is live when the extension says so and has written lately.
    pub fn is_live(&self, now_ms: u64) -> bool {
        self.state == BroadcastState::Live && now_ms.saturating_sub(self.heartbeat_ms) <= STALE_AFTER_MS
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.read_exact_at(buf, off)
}
#[cfg(unix)]
fn write_at(f: &File, buf: &[u8], off: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    f.write_all_at(buf, off)
}
#[cfg(not(unix))]
fn read_at(_: &File, _: &mut [u8], _: u64) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "broadcast ring is iOS/macOS only"))
}
#[cfg(not(unix))]
fn write_at(_: &File, _: &[u8], _: u64) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "broadcast ring is iOS/macOS only"))
}

fn rd_u32(f: &File, off: u64) -> io::Result<u32> {
    let mut b = [0u8; 4];
    read_at(f, &mut b, off)?;
    Ok(u32::from_le_bytes(b))
}
fn rd_u64(f: &File, off: u64) -> io::Result<u64> {
    let mut b = [0u8; 8];
    read_at(f, &mut b, off)?;
    Ok(u64::from_le_bytes(b))
}

/// The app's end of the ring.
pub struct RingReader {
    file: File,
    /// The session the cursor belongs to.
    session: u64,
    /// Next sample index to hand out.
    cursor: u64,
}

impl RingReader {
    /// Opens the ring if the extension has created it; `Ok(None)` before the first broadcast.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        let file = match OpenOptions::new().read(true).write(true).open(path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let mut reader = Self { file, session: 0, cursor: 0 };
        match reader.header()? {
            Some(h) => {
                reader.session = h.session;
                // Join live audio now, not the backlog of an earlier take.
                reader.cursor = h.write_index;
            }
            None => return Ok(None),
        }
        Ok(Some(reader))
    }

    /// The header, or `None` when the file is not (yet) a ring this code understands.
    pub fn header(&self) -> io::Result<Option<Header>> {
        let len = self.file.metadata()?.len();
        if len < HEADER_LEN {
            return Ok(None);
        }
        if rd_u32(&self.file, 0)? != MAGIC || rd_u32(&self.file, 4)? != VERSION {
            return Ok(None);
        }
        let capacity = rd_u32(&self.file, OFF_CAPACITY)?;
        if capacity == 0 {
            return Ok(None);
        }
        Ok(Some(Header {
            sample_rate: rd_u32(&self.file, 8)?,
            capacity,
            write_index: rd_u64(&self.file, OFF_WRITE_INDEX)?,
            heartbeat_ms: rd_u64(&self.file, OFF_HEARTBEAT)?,
            state: BroadcastState::from_raw(rd_u32(&self.file, OFF_STATE)?),
            flags: rd_u32(&self.file, OFF_FLAGS)?,
            session: rd_u64(&self.file, OFF_SESSION)?,
        }))
    }

    /// Everything written since the last poll.
    pub fn poll(&mut self) -> io::Result<Poll> {
        let Some(h) = self.header()? else { return Ok(Poll::Idle) };
        if h.session != self.session {
            // A new broadcast: its index started again at zero.
            self.session = h.session;
            self.cursor = 0;
        }
        if h.write_index <= self.cursor {
            return Ok(Poll::Idle);
        }
        let cap = h.capacity as u64;
        let mut lost = 0u64;
        // Fell more than a ring behind: the oldest samples are gone.
        if h.write_index - self.cursor > cap {
            lost = h.write_index - self.cursor - cap;
            self.cursor = h.write_index - cap;
        }
        let from = self.cursor;
        let count = (h.write_index - from) as usize;
        let raw = self.copy_samples(from, count, cap)?;

        // Did the writer lap what was just copied?
        let after = rd_u64(&self.file, OFF_WRITE_INDEX)?;
        if after.saturating_sub(from) > cap {
            let newest_safe = after - cap;
            lost += newest_safe - from;
            self.cursor = newest_safe;
            return Ok(Poll::Samples { samples: Vec::new(), lost });
        }
        self.cursor = from + count as u64;
        let samples = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
        Ok(Poll::Samples { samples, lost })
    }

    fn copy_samples(&self, from: u64, count: usize, cap: u64) -> io::Result<Vec<u8>> {
        let mut out = vec![0u8; count * 2];
        let start = from % cap;
        let first = ((cap - start) as usize).min(count);
        read_at(&self.file, &mut out[..first * 2], HEADER_LEN + start * 2)?;
        if first < count {
            read_at(&self.file, &mut out[first * 2..], HEADER_LEN)?;
        }
        Ok(out)
    }

    /// Asks the extension to end the broadcast (it checks on every buffer). Used when the
    /// recording stops, so a broadcast does not outlive it.
    pub fn request_stop(&self) -> io::Result<()> {
        let flags = rd_u32(&self.file, OFF_FLAGS)? | FLAG_STOP_REQUESTED;
        write_at(&self.file, &flags.to_le_bytes(), OFF_FLAGS)
    }

    /// Overwrites the audio with zeros. The ring holds up to a minute of other people's voices in
    /// plain PCM on disk; the app scrubs it when a recording ends and at launch, so that does not
    /// outlive the meeting it was captured for.
    pub fn scrub(&self) -> io::Result<()> {
        let Some(h) = self.header()? else { return Ok(()) };
        let zeros = vec![0u8; 64 * 1024];
        let mut left = h.capacity as u64 * 2;
        let mut off = HEADER_LEN;
        while left > 0 {
            let n = left.min(zeros.len() as u64) as usize;
            write_at(&self.file, &zeros[..n], off)?;
            off += n as u64;
            left -= n as u64;
        }
        Ok(())
    }

    /// Clears the flag; the app does this before it starts waiting for a new broadcast.
    pub fn clear_stop_request(&self) -> io::Result<()> {
        let flags = rd_u32(&self.file, OFF_FLAGS)? & !FLAG_STOP_REQUESTED;
        write_at(&self.file, &flags.to_le_bytes(), OFF_FLAGS)
    }
}

/// Where the gate lives, given the ring's path.
pub fn gate_path_for(ring: &Path) -> PathBuf {
    ring.with_file_name(GATE_FILE_NAME)
}

/// The app's end of the capture gate (see the module docs). The extension only ever reads it.
#[derive(Debug, Clone)]
pub struct CaptureGate {
    path: PathBuf,
}

impl CaptureGate {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Opens the gate, or keeps it open: stamps it with `now_ms`. Call about once a second.
    pub fn stamp(&self, now_ms: u64) -> io::Result<()> {
        let mut b = Vec::with_capacity(12);
        b.extend_from_slice(GATE_MAGIC);
        b.extend_from_slice(&now_ms.to_le_bytes());
        std::fs::write(&self.path, b)
    }

    /// Closes the gate. Idempotent.
    pub fn close(&self) {
        let _ = std::fs::remove_file(&self.path);
    }

    /// True when the gate is stamped and the stamp is fresh. The extension's rule, in Rust.
    pub fn is_open(&self, now_ms: u64) -> bool {
        let Ok(b) = std::fs::read(&self.path) else { return false };
        if b.len() < 12 || &b[..4] != GATE_MAGIC {
            return false;
        }
        let stamp = u64::from_le_bytes(b[4..12].try_into().unwrap());
        now_ms.abs_diff(stamp) <= GATE_STALE_MS
    }
}

/// The extension's end, in Rust. The real writer is Swift; this one exists so the reader can be
/// tested, and so a Mac harness can fake a broadcast.
pub struct RingWriter {
    file: File,
    capacity: u64,
    written: u64,
}

impl RingWriter {
    pub fn create(path: &Path, capacity: u32, session: u64) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(path)?;
        file.set_len(HEADER_LEN + capacity as u64 * 2)?;
        let w = Self { file, capacity: capacity as u64, written: 0 };
        write_at(&w.file, &MAGIC.to_le_bytes(), 0)?;
        write_at(&w.file, &VERSION.to_le_bytes(), 4)?;
        write_at(&w.file, &SAMPLE_RATE.to_le_bytes(), 8)?;
        write_at(&w.file, &capacity.to_le_bytes(), OFF_CAPACITY)?;
        write_at(&w.file, &session.to_le_bytes(), OFF_SESSION)?;
        w.set_state(BroadcastState::Live)?;
        Ok(w)
    }

    pub fn set_state(&self, s: BroadcastState) -> io::Result<()> {
        write_at(&self.file, &s.raw().to_le_bytes(), OFF_STATE)
    }

    pub fn append(&mut self, samples: &[i16], heartbeat_ms: u64) -> io::Result<()> {
        for chunk in samples.chunks(self.capacity as usize) {
            let start = self.written % self.capacity;
            let first = ((self.capacity - start) as usize).min(chunk.len());
            let bytes: Vec<u8> = chunk.iter().flat_map(|s| s.to_le_bytes()).collect();
            write_at(&self.file, &bytes[..first * 2], HEADER_LEN + start * 2)?;
            if first < chunk.len() {
                write_at(&self.file, &bytes[first * 2..], HEADER_LEN)?;
            }
            self.written += chunk.len() as u64;
            write_at(&self.file, &self.written.to_le_bytes(), OFF_WRITE_INDEX)?;
        }
        write_at(&self.file, &heartbeat_ms.to_le_bytes(), OFF_HEARTBEAT)
    }

    pub fn stop_requested(&self) -> io::Result<bool> {
        Ok(rd_u32(&self.file, OFF_FLAGS)? & FLAG_STOP_REQUESTED != 0)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn ring(cap: u32) -> (tempfile::TempDir, std::path::PathBuf, RingWriter) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ring.pcm");
        let w = RingWriter::create(&path, cap, 7).unwrap();
        (dir, path, w)
    }

    fn samples(p: Poll) -> (Vec<f32>, u64) {
        match p {
            Poll::Samples { samples, lost } => (samples, lost),
            Poll::Idle => (Vec::new(), 0),
        }
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(RingReader::open(&dir.path().join("none")).unwrap().is_none());
    }

    #[test]
    fn joins_live_and_reads_in_order() {
        let (_d, path, mut w) = ring(100);
        w.append(&[1, 2, 3], now_ms()).unwrap(); // backlog before the app joined
        let mut r = RingReader::open(&path).unwrap().unwrap();
        assert_eq!(r.poll().unwrap(), Poll::Idle);
        w.append(&[16384, -16384], now_ms()).unwrap();
        let (s, lost) = samples(r.poll().unwrap());
        assert_eq!(s, vec![0.5, -0.5]);
        assert_eq!(lost, 0);
        assert_eq!(r.poll().unwrap(), Poll::Idle);
    }

    #[test]
    fn wraps_around_the_end() {
        let (_d, path, mut w) = ring(10);
        let mut r = RingReader::open(&path).unwrap().unwrap();
        let mut all = Vec::new();
        for i in 0..6 {
            let block: Vec<i16> = (0..4).map(|k| (i * 4 + k) as i16).collect();
            w.append(&block, now_ms()).unwrap();
            let (s, lost) = samples(r.poll().unwrap());
            assert_eq!(lost, 0);
            all.extend(s.iter().map(|v| (v * 32768.0).round() as i32));
        }
        assert_eq!(all, (0..24).collect::<Vec<i32>>());
    }

    #[test]
    fn a_reader_a_ring_behind_counts_the_loss() {
        let (_d, path, mut w) = ring(10);
        let mut r = RingReader::open(&path).unwrap().unwrap();
        let block: Vec<i16> = (0..25).collect();
        w.append(&block, now_ms()).unwrap();
        let (s, lost) = samples(r.poll().unwrap());
        assert_eq!(lost, 15);
        let got: Vec<i32> = s.iter().map(|v| (v * 32768.0).round() as i32).collect();
        assert_eq!(got, (15..25).collect::<Vec<i32>>());
    }

    #[test]
    fn a_new_session_starts_over() {
        let (_d, path, mut w) = ring(50);
        let mut r = RingReader::open(&path).unwrap().unwrap();
        w.append(&[1; 30], now_ms()).unwrap();
        let _ = r.poll().unwrap();
        drop(w);
        let mut w2 = RingWriter::create(&path, 50, 8).unwrap();
        w2.append(&[32767; 5], now_ms()).unwrap();
        let (s, _) = samples(r.poll().unwrap());
        assert_eq!(s.len(), 5);
    }

    #[test]
    fn liveness_needs_a_fresh_heartbeat() {
        let (_d, path, mut w) = ring(10);
        w.append(&[1], 1_000).unwrap();
        let h = RingReader::open(&path).unwrap().unwrap().header().unwrap().unwrap();
        assert!(h.is_live(2_000));
        assert!(!h.is_live(1_000 + STALE_AFTER_MS + 1));
        w.set_state(BroadcastState::Stopped).unwrap();
        let h = RingReader::open(&path).unwrap().unwrap().header().unwrap().unwrap();
        assert!(!h.is_live(1_001));
    }

    #[test]
    fn stop_request_reaches_the_writer() {
        let (_d, path, w) = ring(10);
        let r = RingReader::open(&path).unwrap().unwrap();
        assert!(!w.stop_requested().unwrap());
        r.request_stop().unwrap();
        assert!(w.stop_requested().unwrap());
        r.clear_stop_request().unwrap();
        assert!(!w.stop_requested().unwrap());
    }

    #[test]
    fn scrub_zeroes_the_audio_and_keeps_the_header() {
        let (_d, path, mut w) = ring(100);
        w.append(&[5; 60], now_ms()).unwrap();
        let mut r = RingReader::open(&path).unwrap().unwrap();
        r.cursor = 0;
        r.scrub().unwrap();
        assert_eq!(r.header().unwrap().unwrap().write_index, 60);
        let (s, _) = samples(r.poll().unwrap());
        assert_eq!(s.len(), 60);
        assert!(s.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn the_gate_is_closed_until_stamped_and_after_close() {
        let dir = tempfile::tempdir().unwrap();
        let gate = CaptureGate::new(gate_path_for(&dir.path().join("ring.pcm")));
        assert!(gate.path.ends_with(GATE_FILE_NAME));
        assert!(!gate.is_open(1_000));
        gate.stamp(1_000).unwrap();
        assert!(gate.is_open(1_000));
        assert!(gate.is_open(1_000 + GATE_STALE_MS));
        // The app died: nobody refreshed the stamp.
        assert!(!gate.is_open(1_000 + GATE_STALE_MS + 1));
        gate.stamp(9_000).unwrap();
        assert!(gate.is_open(9_500));
        gate.close();
        assert!(!gate.is_open(9_500));
        gate.close(); // idempotent
    }

    #[test]
    fn a_damaged_gate_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let gate = CaptureGate::new(dir.path().join("g"));
        std::fs::write(&gate.path, b"SKGT\x01").unwrap();
        assert!(!gate.is_open(1));
        std::fs::write(&gate.path, [0u8; 12]).unwrap();
        assert!(!gate.is_open(0));
    }

    #[test]
    fn a_foreign_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x");
        std::fs::write(&path, vec![0u8; 200]).unwrap();
        assert!(RingReader::open(&path).unwrap().is_none());
    }

    /// Drives the gate for `scripts/test-broadcast-ring.sh`:
    /// `SKJALD_GATE_ACTION` = `open` | `stale` | `close`, on `SKJALD_BROADCAST_GATE`.
    #[test]
    #[ignore]
    fn gate_action_for_the_swift_harness() {
        let gate = CaptureGate::new(std::env::var("SKJALD_BROADCAST_GATE").expect("SKJALD_BROADCAST_GATE").into());
        match std::env::var("SKJALD_GATE_ACTION").expect("SKJALD_GATE_ACTION").as_str() {
            "open" => gate.stamp(now_ms()).unwrap(),
            "stale" => gate.stamp(now_ms() - GATE_STALE_MS - 5_000).unwrap(),
            "close" => gate.close(),
            other => panic!("unknown action {other}"),
        }
    }

    /// Checks what the Swift writer left, after a gate scenario: `SKJALD_EXPECT` = `empty`
    /// (nothing written) or `ramp` (the 1000 sample ramp).
    #[test]
    #[ignore]
    fn ring_matches_expectation_from_the_swift_harness() {
        let path = std::env::var("SKJALD_BROADCAST_RING").expect("SKJALD_BROADCAST_RING");
        let mut r = RingReader::open(Path::new(&path)).unwrap().expect("ring");
        r.cursor = 0;
        let h = r.header().unwrap().unwrap();
        match std::env::var("SKJALD_EXPECT").expect("SKJALD_EXPECT").as_str() {
            "empty" => {
                assert_eq!(h.write_index, 0, "the extension wrote with the gate closed");
                // Not a sample of audio anywhere in the ring body either.
                let body = std::fs::read(&path).unwrap();
                assert!(body[HEADER_LEN as usize..].iter().all(|b| *b == 0));
            }
            "ramp" => {
                assert_eq!(h.write_index, 1000);
                let (s, _) = samples(r.poll().unwrap());
                let got: Vec<i32> = s.iter().map(|v| (v * 32768.0).round() as i32).collect();
                assert_eq!(got, (0..1000).collect::<Vec<i32>>());
            }
            other => panic!("unknown expectation {other}"),
        }
        // The heartbeat is independent of the gate.
        assert!(h.heartbeat_ms > 0);
    }

    /// Reads a ring written by the Swift writer. Run by `scripts/test-broadcast-ring.sh`.
    #[test]
    #[ignore]
    fn reads_what_the_swift_writer_wrote() {
        let path = std::env::var("SKJALD_BROADCAST_RING").expect("SKJALD_BROADCAST_RING");
        let mut r = RingReader::open(Path::new(&path)).unwrap().expect("ring");
        let h = r.header().unwrap().unwrap();
        assert_eq!(h.sample_rate, SAMPLE_RATE);
        assert_eq!(h.session, 4242);
        // The harness wrote 1000 ramp samples (0..1000) after the header; join from the start.
        r.cursor = 0;
        let (s, lost) = samples(r.poll().unwrap());
        assert_eq!(lost, 0);
        let got: Vec<i32> = s.iter().map(|v| (v * 32768.0).round() as i32).collect();
        assert_eq!(got.len(), 1000);
        assert_eq!(got, (0..1000).collect::<Vec<i32>>());
    }
}
