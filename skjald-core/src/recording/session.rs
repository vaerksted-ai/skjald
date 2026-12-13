//! The recording engine of the native app: one take, from Record to a saved meeting.
//!
//! The host (Swift) owns the microphone: it configures `AVAudioSession`, taps `AVAudioEngine`,
//! converts to 16 kHz mono `f32` and calls [`RecordingEngine::push_audio`]. Everything that
//! decides what happens to those samples lives here, so it is testable without a device:
//!
//! * the **persistence gate** (`gate.rs`): where everyone must agree, audio stays in memory until
//!   [`release_hold`](RecordingEngine::release_hold); [`discard`](RecordingEngine::discard)
//!   throws it away; past 10 minutes the take is dropped and the overflow event fires;
//! * the **file**: `<app data>/skjald-recordings/<name>_<date>/audio.wav`, created only once
//!   writing is allowed (the Tauri app creates the folder at start; here nothing touches the disk
//!   before consent);
//! * **markers and notes** (`journal.rs`), mirrored to the meeting folder once writing is allowed;
//! * **live transcription**: an energy segmenter cuts utterances for the registered
//!   [`Transcriber`], on its own thread, emitting `transcript-update` like the Tauri worker. Each line is
//!   also journaled beside the audio (`lines.rs`), so a take killed before Stop keeps its words;
//! * **stop**: drains the transcriber, finishes the file and saves the meeting (`save.rs`).
//!
//! Events carry the Tauri app's names and payloads: `recording-starting`, `recording-started`,
//! `recording-paused`, `recording-resumed`, `recording-shutdown-progress`, `recording-stopped`,
//! `transcript-update`, `transcription-error`, `recording-persistence-hold-overflow`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::json;
use sqlx::SqlitePool;

use crate::database::repositories::recording_extras::{CalendarEventLink, ConsentRecord, Gap, RecordingExtras};
use crate::host::Host;

use super::gate::{HeldChunk, HoldStatus, Offer, PersistenceGate, HOLD_CAP_SECONDS};
use super::journal::{ExtrasJournal, JOURNAL_FILE};
use super::lines as line_journal;
use super::recover::{self, RecoverableTake, TakeInfo, TAKE_INFO_FILE};
use super::save::{save_take, SavedLine, SavedTake, SpeechRecord};
use super::segmenter::{Segmenter, Utterance, SAMPLE_RATE};
use super::transcribe::{TranscribedLine, Transcriber};
use super::wav::{WavWriter, AUDIO_FILE};

/// What a take's failure says when no speech engine is registered at all (the message is also what
/// `onboarding::is_waiting_for_model` recognises, so such a take is transcribed once a model arrives).
pub const NO_ENGINE_DETAIL: &str = "There is no speech recognition engine in this build";

/// Languages the in-meeting menu offers. Anything else is refused.
pub const MEETING_LANGUAGES: &[&str] = &["auto", "da", "en", "de"];
/// Folder (inside the app data directory) the takes are kept in.
pub const RECORDINGS_DIR: &str = "skjald-recordings";
/// How long Stop waits for the transcriber to finish the last utterances.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(120);
/// The file's header is refreshed this often, so a crash leaves a playable file.
const FLUSH_EVERY_SAMPLES: u64 = SAMPLE_RATE as u64 * 5;
/// The most languages the status label names.
const MAX_HEARD: usize = 3;
/// How often the transcription thread looks again at whether the app is back in front.
const FOREGROUND_POLL: Duration = Duration::from_millis(250);
/// How many utterances may wait to be read: while the app is out of view (a phone locked mid-meeting) Whisper
/// cannot run there (no GPU in the background), and while it is in front an engine slower than speech falls
/// behind. The speech is kept and read in order when the app returns or the engine catches up. Past this the rest
/// of the take is left for "Transcribe the rest", so memory stays bounded and no gap opens in the middle.
const MAX_WAITING_UTTERANCES: usize = 30;
/// Why a take is partial when live text could not catch up.
pub const PAUSED_OUT_OF_VIEW_DETAIL: &str =
    "Live text paused while the app was out of view, so the rest of the take was not transcribed. The audio is kept: transcribe the rest to fill the gap.";
/// Why a take is partial when the app was in front but the speech engine could not keep up with the speech.
pub const FELL_BEHIND_DETAIL: &str =
    "Live text could not keep up with the speech, so the rest of the take was not transcribed. The audio is kept: transcribe the rest to fill the gap.";
/// Sent once per take when the speech waiting would take longer than [`FALLING_BEHIND_SECS`] to read.
pub const FALLING_BEHIND_EVENT: &str = "transcription-falling-behind";
/// Queued speech that would take longer than this to read means live text has stopped being live.
const FALLING_BEHIND_SECS: f64 = 30.0;

// Utterances that are already waiting are read together, up to one Whisper window (30 s), because
// Whisper pays for the whole window however short the clip is (the Mac worker does the same). Nothing
// is held back to wait for a partner: with an empty queue an utterance goes through alone.

/// Speech (plus the silence put between utterances) that goes into one call; a little under the window.
const MERGE_MAX_SECS: f64 = 28.0;
/// Silence put between merged utterances so the engine still hears separate ones.
const MERGE_GAP_SECS: f64 = 0.3;
/// Utterances further apart than this are different turns of the conversation and keep their own call.
const MERGE_MAX_PAUSE_SECS: f64 = 4.0;

/// Whether the app is in front (the GPU is only available then on iOS).
type ForegroundProbe = Arc<dyn Fn() -> bool + Send + Sync>;

struct Pcm(Vec<f32>);
impl HeldChunk for Pcm {
    fn sample_count(&self) -> usize {
        self.0.len()
    }
}

/// What one start asks for.
#[derive(Debug, Clone, Default)]
pub struct StartOptions {
    /// "Meeting - Oct 1, 10:00" or the calendar event's title; the host decides the default.
    pub title: String,
}

/// A snapshot for the screen: the same facts as the Tauri `get_recording_state`, plus what the
/// screen would otherwise have to track itself.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordingState {
    pub is_recording: bool,
    pub is_paused: bool,
    pub stopping: bool,
    /// Seconds of audio recorded (pauses excluded): what the counter shows.
    pub active_duration: f64,
    /// Seconds since Record.
    pub recording_duration: f64,
    pub total_pause_duration: f64,
    pub title: Option<String>,
    pub marker_count: usize,
    pub note_count: usize,
    /// Languages heard so far, in the order first heard (at most three).
    pub heard_languages: Vec<String>,
    /// The last finished line, for the live caption.
    pub latest_line: String,
    pub line_count: usize,
    /// The meeting's chosen language; `None` is auto-detect.
    pub language: Option<String>,
    pub hold: HoldStatus,
}

impl RecordingState {
    fn idle() -> Self {
        RecordingState {
            is_recording: false,
            is_paused: false,
            stopping: false,
            active_duration: 0.0,
            recording_duration: 0.0,
            total_pause_duration: 0.0,
            title: None,
            marker_count: 0,
            note_count: 0,
            heard_languages: Vec::new(),
            latest_line: String::new(),
            line_count: 0,
            language: None,
            hold: HoldStatus::none(),
        }
    }
}

/// What Stop produced.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StopOutcome {
    /// The saved session; `None` when the take was discarded (or never kept).
    pub meeting_id: Option<String>,
    pub discarded: bool,
    pub folder_path: Option<String>,
    /// Seconds of audio recorded.
    pub duration: f64,
}

/// State the transcription thread shares with the engine.
#[derive(Default)]
struct Shared {
    lines: Mutex<Vec<SavedLine>>,
    /// The first reason live transcription stopped early (later ones are consequences).
    failure: Mutex<Option<String>>,
    heard: Mutex<Vec<String>>,
    /// Provider keys of the engines that read lines, in order of first use (`meetings.transcription_engines`).
    engines: Mutex<Vec<String>>,
    language: Mutex<Option<String>>,
    discarded: AtomicBool,
    /// Where `lines` are journaled while the take is being recorded (see [`super::lines`]).
    journal: Mutex<LineJournal>,
    /// Stop gave up waiting for the transcriber: the take is saved without what it has not read, so
    /// whatever it finishes later must not be written beside it.
    abandoned: AtomicBool,
}

/// Which of `Shared::lines` are already in the take's folder.
#[derive(Default)]
struct LineJournal {
    folder: PathBuf,
    /// Writing is allowed: nothing is held for consent (set again by `release_hold`).
    open: bool,
    /// How many lines are written.
    written: usize,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Appends the lines read since the last call to the take's folder, so a kill keeps the transcript.
/// Nothing is written while the take is held for consent, after it was discarded, or once Stop gave up
/// on the transcriber. Takes `lines` before the journal, and `discard` clears `lines` before it deletes
/// the folder, so a write in flight finishes first and none starts after.
fn journal_lines(shared: &Shared) {
    let lines = lock(&shared.lines);
    if shared.discarded.load(Ordering::SeqCst) || shared.abandoned.load(Ordering::SeqCst) {
        return;
    }
    let mut journal = lock(&shared.journal);
    if !journal.open || journal.written >= lines.len() {
        return;
    }
    match line_journal::append(&journal.folder, &lines[journal.written..]) {
        Ok(()) => journal.written = lines.len(),
        Err(e) => log::warn!("Could not journal the transcript to {}: {e}", journal.folder.display()),
    }
}

/// `recording-write-failed` reason: the storage is full.
pub const WRITE_FAILED_DISK_FULL: &str = "disk_full";
/// `recording-write-failed` reason: the audio file could not be written for another reason.
pub const WRITE_FAILED_OTHER: &str = "write_error";

/// Whether a failed write was the storage being full (ENOSPC on Unix, the two disk-full codes on Windows).
fn write_failure_reason(e: &std::io::Error) -> &'static str {
    #[cfg(unix)]
    const FULL: &[i32] = &[28];
    #[cfg(windows)]
    const FULL: &[i32] = &[112, 39];
    #[cfg(not(any(unix, windows)))]
    const FULL: &[i32] = &[];
    match e.raw_os_error() {
        Some(code) if FULL.contains(&code) => WRITE_FAILED_DISK_FULL,
        _ => WRITE_FAILED_OTHER,
    }
}

struct Worker {
    tx: Sender<Utterance>,
    done: Receiver<()>,
}

struct Active {
    title: String,
    folder: PathBuf,
    started_at: DateTime<Utc>,
    started: Instant,
    paused_since: Option<Instant>,
    total_pause: Duration,
    active_samples: u64,
    stopping: bool,
    /// `None`: no hold was armed, audio is written as it arrives.
    gate: Option<PersistenceGate<Pcm>>,
    overflow_reported: bool,
    /// The audio file could not be written (disk full, folder gone). Nothing more is counted or
    /// transcribed for this take, so the clock and the transcript never run past the audio kept.
    write_failed: bool,
    writer: Option<WavWriter>,
    samples_since_flush: u64,
    journal: ExtrasJournal,
    gaps: Vec<Gap>,
    consent: Option<ConsentRecord>,
    calendar_event: Option<CalendarEventLink>,
    segmenter: Segmenter,
    worker: Option<Worker>,
    shared: Arc<Shared>,
    /// Skjald Cloud: this take is only recorded; its audio goes up after Stop (`cloud::jobs`).
    cloud: bool,
}

impl Active {
    fn held(&self) -> bool {
        self.gate.as_ref().is_some_and(|g| g.state() == super::gate::HoldState::Held)
    }

    /// Disk may be written: nothing is being held for consent and the take was not discarded.
    fn may_write(&self) -> bool {
        !self.held() && !self.shared.discarded.load(Ordering::SeqCst)
    }

    /// Writes `samples` to the take's audio file. Returns why it failed, once, the first time it
    /// does (`WRITE_FAILED_DISK_FULL` or `WRITE_FAILED_OTHER`); what was written before stays valid
    /// (the header only counts bytes that went in), so Stop still saves the take as far as it got.
    fn write(&mut self, samples: &[f32]) -> Option<&'static str> {
        if self.write_failed {
            return None;
        }
        if self.writer.is_none() {
            let created = std::fs::create_dir_all(&self.folder)
                .and_then(|_| WavWriter::create(&self.folder.join(AUDIO_FILE), SAMPLE_RATE as u32));
            match created {
                Ok(w) => {
                    self.writer = Some(w);
                    self.mirror_take_info();
                }
                Err(e) => {
                    log::error!("Could not start the audio file in {}: {e}", self.folder.display());
                    self.write_failed = true;
                    return Some(write_failure_reason(&e));
                }
            }
        }
        if let Some(w) = self.writer.as_mut() {
            if let Err(e) = w.write_samples(samples) {
                log::error!("Could not write audio: {e}");
                self.write_failed = true;
                return Some(write_failure_reason(&e));
            }
            self.samples_since_flush += samples.len() as u64;
            if self.samples_since_flush >= FLUSH_EVERY_SAMPLES {
                self.samples_since_flush = 0;
                let _ = w.flush();
            }
        }
        None
    }

    /// What a crash must not lose besides the audio and the journal: who and what this take is.
    fn mirror_take_info(&self) {
        if !self.may_write() || self.writer.is_none() {
            return;
        }
        let info = TakeInfo {
            title: self.title.clone(),
            started_at: self.started_at.to_rfc3339(),
            calendar_event: self.calendar_event.clone(),
            consent: self.consent.clone(),
            gaps: self.gaps.clone(),
        };
        if let Err(e) = info.write_to(&self.folder) {
            log::warn!("Could not write {TAKE_INFO_FILE} to {}: {e}", self.folder.display());
        }
    }

    fn mirror_journal(&self) {
        if self.may_write() && !self.journal.is_empty() && std::fs::create_dir_all(&self.folder).is_ok() {
            if let Err(e) = self.journal.write_to(&self.folder) {
                log::warn!("Could not journal markers and notes to {}: {e}", self.folder.display());
            }
        }
    }

    fn active_seconds(&self) -> f64 {
        self.active_samples as f64 / SAMPLE_RATE as f64
    }

    fn pause_total(&self) -> Duration {
        self.total_pause + self.paused_since.map(|s| s.elapsed()).unwrap_or_default()
    }
}

pub struct RecordingEngine {
    host: Arc<dyn Host>,
    pool: SqlitePool,
    hold_armed: AtomicBool,
    /// Armed for the NEXT start by [`RecordingEngine::set_cloud_mode`].
    cloud_armed: AtomicBool,
    transcriber: RwLock<Option<Arc<dyn Transcriber>>>,
    foreground: ForegroundProbe,
    inner: Mutex<Option<Active>>,
}

fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn wall_clock_stamp() -> String {
    Utc::now().format("%H:%M:%S").to_string()
}

impl RecordingEngine {
    pub fn new(host: Arc<dyn Host>, pool: SqlitePool) -> Self {
        RecordingEngine {
            host,
            pool,
            hold_armed: AtomicBool::new(false),
            cloud_armed: AtomicBool::new(false),
            transcriber: RwLock::new(None),
            foreground: Arc::new(crate::foreground::is_foreground),
            inner: Mutex::new(None),
        }
    }

    /// Tests stand in for the app going out of view.
    #[cfg(test)]
    fn set_foreground_probe(&mut self, probe: impl Fn() -> bool + Send + Sync + 'static) {
        self.foreground = Arc::new(probe);
    }

    /// Registers (or removes) the speech-to-text engine. Read when a recording starts.
    pub fn set_transcriber(&self, transcriber: Option<Arc<dyn Transcriber>>) {
        *self.transcriber.write().unwrap_or_else(|e| e.into_inner()) = transcriber;
    }

    pub fn has_transcriber(&self) -> bool {
        self.transcriber.read().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Arms a hold for the NEXT start: until it is released the audio stays in memory (capped at
    /// 10 minutes) and nothing is written. Consumed by the next start whether or not it succeeds.
    pub fn arm_hold(&self, armed: bool) {
        self.hold_armed.store(armed, Ordering::SeqCst);
    }

    /// Skjald Cloud (chosen and connected, `cloud::run::processor_if_cloud`): the NEXT start only
    /// records, nothing is transcribed (and no engine is needed) while it runs, and Stop uploads the
    /// audio. Consumed by the next start whether or not it succeeds.
    pub fn set_cloud_mode(&self, on: bool) {
        self.cloud_armed.store(on, Ordering::SeqCst);
    }

    fn recordings_dir(&self) -> PathBuf {
        self.host.app_data_dir().join(RECORDINGS_DIR)
    }

    /// Where the next take would be written, for the free-space check.
    pub fn storage_dir(&self) -> PathBuf {
        self.recordings_dir()
    }

    fn folder_for(&self, title: &str, now: DateTime<Utc>) -> PathBuf {
        let base = self.recordings_dir();
        let name = {
            let n = sanitize_filename(title);
            if n.is_empty() { "Meeting".to_string() } else { n }
        };
        let stem = format!("{}_{}", name, now.format("%Y-%m-%d_%H-%M"));
        let mut folder = base.join(&stem);
        let mut n = 2;
        while folder.exists() {
            folder = base.join(format!("{stem}_{n}"));
            n += 1;
        }
        folder
    }

    pub fn start(&self, options: StartOptions) -> Result<(), String> {
        let hold = self.hold_armed.swap(false, Ordering::SeqCst);
        let cloud = self.cloud_armed.swap(false, Ordering::SeqCst);
        let mut guard = lock(&self.inner);
        if guard.is_some() {
            return Err("A recording is already in progress".to_string());
        }
        self.host.emit("recording-starting", json!({ "message": "Recording initialization started" }));

        let now = Utc::now();
        let title = if options.title.trim().is_empty() { "Meeting".to_string() } else { options.title.trim().to_string() };
        let folder = self.folder_for(&title, now);
        let shared = Arc::new(Shared::default());
        *lock(&shared.journal) = LineJournal { folder: folder.clone(), open: !hold, written: 0 };
        let transcriber = self.transcriber.read().unwrap_or_else(|e| e.into_inner()).clone();
        let worker = match transcriber {
            // Cloud: record only; the segmenter's speech is dropped and nothing is loaded.
            _ if cloud => None,
            Some(t) => {
                t.begin_take();
                Some(spawn_worker(t, shared.clone(), self.host.clone(), self.foreground.clone()))
            }
            None => {
                let detail = NO_ENGINE_DETAIL;
                *lock(&shared.failure) = Some(format!("The transcriber could not be started: {detail}"));
                self.host.emit(
                    "transcription-error",
                    json!({ "error": detail, "userMessage": detail, "actionable": false, "phase": "startup" }),
                );
                None
            }
        };
        *guard = Some(Active {
            folder,
            title,
            started_at: now,
            started: Instant::now(),
            paused_since: None,
            total_pause: Duration::ZERO,
            active_samples: 0,
            stopping: false,
            gate: hold.then(|| PersistenceGate::held_at(HOLD_CAP_SECONDS, SAMPLE_RATE)),
            overflow_reported: false,
            write_failed: false,
            writer: None,
            samples_since_flush: 0,
            journal: ExtrasJournal::default(),
            gaps: Vec::new(),
            consent: None,
            calendar_event: None,
            segmenter: Segmenter::new(),
            worker,
            shared,
            cloud,
        });
        self.host.emit(
            "recording-started",
            json!({ "message": "Recording started successfully", "devices": ["Default Microphone"], "workers": 1, "cloud": cloud }),
        );
        Ok(())
    }

    /// 16 kHz mono samples from the microphone. Ignored while paused, stopping or idle.
    pub fn push_audio(&self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut overflow = false;
        let mut write_failure = None;
        {
            let mut guard = lock(&self.inner);
            let Some(a) = guard.as_mut() else { return };
            if a.paused_since.is_some() || a.stopping || a.shared.discarded.load(Ordering::SeqCst) || a.write_failed {
                return;
            }
            a.active_samples += samples.len() as u64;
            match a.gate.as_mut() {
                Some(gate) => match gate.offer(Pcm(samples.to_vec())) {
                    Offer::Pass(chunk) => write_failure = a.write(&chunk.0),
                    Offer::Kept | Offer::Dropped => {}
                    Offer::Overflow => {
                        if !a.overflow_reported {
                            a.overflow_reported = true;
                            overflow = true;
                        }
                    }
                },
                None => write_failure = a.write(samples),
            }
            let utterances = a.segmenter.feed(samples);
            if let Some(w) = &a.worker {
                for u in utterances {
                    let _ = w.tx.send(u);
                }
            }
        }
        if overflow {
            self.host.emit("recording-persistence-hold-overflow", json!({ "capSeconds": HOLD_CAP_SECONDS }));
        }
        if let Some(reason) = write_failure {
            self.host.emit("recording-write-failed", json!({ "reason": reason }));
        }
    }

    pub fn pause(&self) -> Result<(), String> {
        {
            let mut guard = lock(&self.inner);
            let a = guard.as_mut().ok_or("No recording is currently active")?;
            if a.paused_since.is_none() {
                a.paused_since = Some(Instant::now());
            }
        }
        self.host.emit("recording-paused", json!({ "message": "Recording paused" }));
        Ok(())
    }

    pub fn resume(&self) -> Result<(), String> {
        {
            let mut guard = lock(&self.inner);
            let a = guard.as_mut().ok_or("No recording is currently active")?;
            if let Some(since) = a.paused_since.take() {
                a.total_pause += since.elapsed();
            }
        }
        self.host.emit("recording-resumed", json!({ "message": "Recording resumed" }));
        Ok(())
    }

    pub fn state(&self) -> RecordingState {
        let guard = lock(&self.inner);
        let Some(a) = guard.as_ref() else { return RecordingState::idle() };
        let lines = lock(&a.shared.lines);
        let state = RecordingState {
            is_recording: true,
            is_paused: a.paused_since.is_some(),
            stopping: a.stopping,
            active_duration: a.active_seconds(),
            recording_duration: a.started.elapsed().as_secs_f64(),
            total_pause_duration: a.pause_total().as_secs_f64(),
            title: Some(a.title.clone()),
            marker_count: a.journal.markers.len(),
            note_count: a.journal.notes.len(),
            heard_languages: lock(&a.shared.heard).clone(),
            latest_line: lines.last().map(|l| l.text.clone()).unwrap_or_default(),
            line_count: lines.len(),
            language: lock(&a.shared.language).clone(),
            hold: a.gate.as_ref().map(HoldStatus::of).unwrap_or_else(HoldStatus::none),
        };
        state
    }

    // ---- consent -----------------------------------------------------------------------------

    pub fn persistence_state(&self) -> HoldStatus {
        let guard = lock(&self.inner);
        guard.as_ref().and_then(|a| a.gate.as_ref()).map(HoldStatus::of).unwrap_or_else(HoldStatus::none)
    }

    /// Consent given: writes what was held (oldest first) and carries on normally. Returns the
    /// seconds flushed. A no-op for a recording without a hold.
    pub fn release_hold(&self) -> Result<f64, String> {
        let mut guard = lock(&self.inner);
        let a = guard.as_mut().ok_or("No recording in progress")?;
        let Some(gate) = a.gate.as_mut() else { return Ok(0.0) };
        let seconds = gate.buffered_seconds();
        let chunks = gate.release();
        let mut write_failure = None;
        for chunk in chunks {
            write_failure = write_failure.or(a.write(&chunk.0));
        }
        a.mirror_journal();
        // The lines read while the take was held are written now, beside the audio.
        lock(&a.shared.journal).open = true;
        journal_lines(&a.shared);
        drop(guard);
        if let Some(reason) = write_failure {
            self.host.emit("recording-write-failed", json!({ "reason": reason }));
        }
        Ok(seconds)
    }

    /// The take is thrown away ("Not now"): drops the held audio and transcript text, and
    /// everything captured from here on. Does not stop the recording; `stop` afterwards deletes
    /// the folder and saves nothing, whether or not a hold was armed.
    pub fn discard(&self) {
        let mut guard = lock(&self.inner);
        let Some(a) = guard.as_mut() else { return };
        if let Some(gate) = a.gate.as_mut() {
            gate.discard();
        }
        a.journal = ExtrasJournal::default();
        a.gaps.clear();
        a.shared.discarded.store(true, Ordering::SeqCst);
        lock(&a.shared.lines).clear();
        // Nothing is kept without agreement, and a crash before Stop must not leave it to be
        // "recovered": the file goes now, not at Stop.
        drop(a.writer.take());
        let _ = std::fs::remove_dir_all(&a.folder);
    }

    /// The consent record kept with the session (announced when, which words, who agreed).
    pub fn set_consent_record(&self, record: ConsentRecord) {
        if let Some(a) = lock(&self.inner).as_mut() {
            a.consent = Some(record);
            a.mirror_take_info();
        }
    }

    // ---- what the screen collects ------------------------------------------------------------

    pub fn add_marker(&self, t: f64) {
        if let Some(a) = lock(&self.inner).as_mut() {
            if a.journal.add_marker(t) {
                a.mirror_journal();
            }
        }
    }

    pub fn add_note(&self, t: f64, text: &str) {
        if let Some(a) = lock(&self.inner).as_mut() {
            if a.journal.add_note(t, text) {
                a.mirror_journal();
            }
        }
    }

    /// Capture stopped for `duration` seconds at `t` (a call held the microphone).
    pub fn add_gap(&self, t: f64, duration: f64, reason: &str) {
        if let Some(a) = lock(&self.inner).as_mut() {
            a.gaps.push(Gap { t, duration, reason: reason.to_string() });
            a.mirror_take_info();
        }
    }

    /// The calendar event this take is for; written onto the meeting when it is saved.
    pub fn set_calendar_event(&self, link: Option<CalendarEventLink>) {
        if let Some(a) = lock(&self.inner).as_mut() {
            a.calendar_event = link;
            a.mirror_take_info();
        }
    }

    /// Sets the language of the recording in progress (`None` or "auto" is auto-detect).
    pub fn set_language(&self, language: Option<String>) -> Result<(), String> {
        let language = language.unwrap_or_else(|| "auto".to_string());
        if !MEETING_LANGUAGES.contains(&language.as_str()) {
            return Err(format!("Unsupported meeting language: {language}"));
        }
        let guard = lock(&self.inner);
        let a = guard.as_ref().ok_or("No recording is currently active")?;
        *lock(&a.shared.language) = (language != "auto").then_some(language);
        Ok(())
    }

    // ---- crash recovery ----------------------------------------------------------------------

    fn active_folder(&self) -> Option<PathBuf> {
        lock(&self.inner).as_ref().map(|a| a.folder.clone())
    }

    /// Takes on disk that never reached Stop, oldest first. The take being recorded now is not one.
    pub async fn recoverable_takes(&self) -> Vec<RecoverableTake> {
        let saved = recover::saved_folders(&self.pool).await;
        let active = self.active_folder();
        recover::scan(&self.recordings_dir(), &saved, active.as_deref()).into_iter().map(|(t, _)| t).collect()
    }

    fn take_folder(&self, id: &str) -> Result<PathBuf, String> {
        // An id is a folder name, never a path.
        if id.is_empty() || id.contains('/') || id.contains('\\') || id == "." || id == ".." {
            return Err("That recording is not here any more.".to_string());
        }
        let folder = self.recordings_dir().join(id);
        if self.active_folder().as_deref() == Some(folder.as_path()) {
            return Err("That recording is still going.".to_string());
        }
        Ok(folder)
    }

    /// Makes a session of an unfinished take (audio repaired, markers, notes and the calendar link
    /// restored). It has no transcript yet; the host transcribes it next. Returns the session id.
    pub async fn recover_take(&self, id: &str) -> Result<String, String> {
        let folder = self.take_folder(id)?;
        let meeting_id = recover::recover_take(&self.pool, &folder).await?;
        self.host.emit("recording-recovered", json!({ "meetingId": meeting_id, "folder_path": folder.to_string_lossy() }));
        Ok(meeting_id)
    }

    /// Saved takes whose folder still holds the WAV: the host encodes each to `audio-compacting.m4a`
    /// and calls [`compact::finish_compaction`](super::compact::finish_compaction). Run at launch,
    /// before anything is encoding: it also removes a half-written encode a crash left behind. The
    /// take being recorded and takes still waiting to be recovered are not listed.
    pub async fn uncompacted_folders(&self) -> Vec<PathBuf> {
        let saved = recover::saved_folders(&self.pool).await;
        let active = self.active_folder();
        let Ok(entries) = std::fs::read_dir(self.recordings_dir()) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let folder = entry.path();
            let name = folder.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if !folder.is_dir() || active.as_deref() == Some(folder.as_path()) || !saved.contains(&name) {
                continue;
            }
            super::compact::sweep_compacting(&folder);
            if folder.join(AUDIO_FILE).is_file() {
                out.push(folder);
            }
        }
        out.sort();
        out
    }

    /// Deletes an unfinished take.
    pub fn discard_take(&self, id: &str) -> Result<(), String> {
        let folder = self.take_folder(id)?;
        recover::discard_take(&self.recordings_dir(), &folder)
    }

    // ---- stop --------------------------------------------------------------------------------

    pub async fn stop(&self) -> Result<StopOutcome, String> {
        self.host.emit(
            "recording-shutdown-progress",
            json!({ "stage": "stopping_audio", "message": "Stopping audio capture...", "progress": 20 }),
        );
        // Mark stopping, hand the last utterance to the transcriber, and let it drain.
        let done = {
            let mut guard = lock(&self.inner);
            let a = guard.as_mut().ok_or("No recording in progress")?;
            if a.stopping {
                return Err("The recording is already stopping".to_string());
            }
            a.stopping = true;
            if let Some(since) = a.paused_since.take() {
                a.total_pause += since.elapsed();
            }
            let tail = a.segmenter.finish();
            a.worker.take().map(|w| {
                for u in tail {
                    let _ = w.tx.send(u);
                }
                w.done // dropping `tx` here ends the worker's loop after the queue
            })
        };
        if let Some(done) = done {
            self.host.emit(
                "recording-shutdown-progress",
                json!({ "stage": "processing_transcripts", "message": "Finishing the transcript...", "progress": 60 }),
            );
            let drained = tokio::task::spawn_blocking(move || done.recv_timeout(DRAIN_TIMEOUT).is_ok())
                .await
                .unwrap_or(false);
            if !drained {
                let a = lock(&self.inner);
                if let Some(a) = a.as_ref() {
                    a.shared.abandoned.store(true, Ordering::SeqCst);
                    lock(&a.shared.failure).get_or_insert_with(|| {
                        "The transcriber stopped responding when the recording ended, so the rest was skipped to save the session."
                            .to_string()
                    });
                }
            }
        }
        self.host.emit(
            "recording-shutdown-progress",
            json!({ "stage": "finalizing", "message": "Finalizing recording and cleaning up resources...", "progress": 90 }),
        );

        let mut a = lock(&self.inner).take().ok_or("No recording in progress")?;
        let ended_at = Utc::now();
        let duration = a.active_seconds();
        let discarded = a.shared.discarded.load(Ordering::SeqCst) || a.held() || a.gate.as_ref().is_some_and(|g| {
            matches!(g.state(), super::gate::HoldState::Discarded | super::gate::HoldState::Overflowed)
        });
        let folder = a.folder.clone();
        let outcome = if discarded {
            // Nothing is kept without agreement: a take still held at Stop counts as not agreed.
            drop(a.writer.take());
            let _ = std::fs::remove_dir_all(&folder);
            StopOutcome { meeting_id: None, discarded: true, folder_path: None, duration }
        } else {
            if let Some(w) = a.writer.take() {
                if let Err(e) = w.finish() {
                    log::warn!("Could not finish the audio file: {e}");
                }
            }
            let lines = std::mem::take(&mut *lock(&a.shared.lines));
            let failure = lock(&a.shared.failure).take();
            let speech = {
                let heard = lock(&a.shared.heard).clone();
                let chosen = lock(&a.shared.language).clone();
                SpeechRecord {
                    engines: lock(&a.shared.engines).clone(),
                    language: (!heard.is_empty()).then(|| heard.join(",")).or(chosen),
                }
            };
            let extras = a.journal.merge_into(RecordingExtras {
                consent: a.consent.take(),
                gaps: std::mem::take(&mut a.gaps),
                ..Default::default()
            });
            let folder_path = folder.exists().then(|| folder.to_string_lossy().to_string());
            let take = SavedTake {
                title: a.title.clone(),
                folder_path: folder_path.clone(),
                platform: None,
                started_at: a.started_at.to_rfc3339(),
                ended_at: ended_at.to_rfc3339(),
                lines,
                extras,
                calendar_event: a.calendar_event.take(),
                transcription_error: failure,
                speech,
            };
            let id = save_take(&self.pool, take).await?;
            let _ = std::fs::remove_file(folder.join(JOURNAL_FILE));
            let _ = std::fs::remove_file(folder.join(TAKE_INFO_FILE));
            line_journal::remove(&folder);
            if a.cloud {
                // A take that was only recorded goes up now. The job writes the transcript and the
                // outcome in the background; a failure is stored on the meeting for the Processing
                // screen. Its speakers come from the cloud result (matched with the voice prints on
                // this device), so the on-device diarization does not run for it.
                let _ = crate::database::repositories::meeting::MeetingsRepository::set_diarization_status(&self.pool, &id, "pending").await;
                let env = crate::cloud::jobs::JobEnv::new(crate::outcome::OutcomeEnv {
                    host: self.host.clone(),
                    builtin: None,
                    hooks: Arc::new(crate::outcome::NoHooks),
                });
                // Offline, signed out or without a plan the take waits on the device and is retried.
                crate::cloud::waiting::start_or_wait(&env, &self.pool, &id).await;
            } else {
                // Who spoke: runs in the background (engines-onnx), a no-op without the engines.
                crate::engines::after_session_saved(self.host.clone(), self.pool.clone(), &id);
            }
            StopOutcome { meeting_id: Some(id), discarded: false, folder_path, duration }
        };

        self.host.emit(
            "recording-shutdown-progress",
            json!({ "stage": "complete", "message": "Recording stopped successfully", "progress": 100 }),
        );
        self.host.emit(
            "recording-stopped",
            json!({
                "message": "Recording stopped",
                "folder_path": outcome.folder_path,
                "meeting_name": a.title,
                "platform": serde_json::Value::Null,
                "started_at": a.started_at.to_rfc3339(),
                "ended_at": ended_at.to_rfc3339(),
                "meetingId": outcome.meeting_id,
                "discarded": outcome.discarded,
                // True when nothing was transcribed while recording: the audio goes to Skjald
                // Cloud once it is saved.
                "cloud": a.cloud,
            }),
        );
        Ok(outcome)
    }
}

// ---- the transcription thread ----------------------------------------------------------------

/// One utterance (or several read together) waiting to be transcribed.
struct Queued {
    /// Seconds from the first sample fed in.
    start: f64,
    /// Recording time the speech covers. For one utterance that is its length; for several read
    /// together it includes the silence between them, which the samples do not.
    span: f64,
    samples: Vec<f32>,
}

impl Queued {
    fn new(u: Utterance) -> Self {
        let span = u.duration();
        Queued { start: u.start, span, samples: u.samples }
    }

    /// Seconds of audio the engine will hear.
    fn secs(&self) -> f64 {
        self.samples.len() as f64 / SAMPLE_RATE as f64
    }

    fn end(&self) -> f64 {
        self.start + self.span
    }
}

/// What waits for the transcriber, oldest first. Capped, so a phone that is out of view or an engine
/// that cannot keep up never piles speech up in memory until iOS kills the app and the audio with it.
#[derive(Default)]
struct Backlog {
    items: VecDeque<Queued>,
    /// Set once an utterance had to be left out: everything after it is left out too, so the lines
    /// stay one unbroken run and "Transcribe the rest" can pick up where they end.
    overflowed: bool,
}

#[derive(Debug, PartialEq)]
enum Pushed {
    Kept,
    LeftOut,
}

impl Backlog {
    fn push(&mut self, utterance: Utterance) -> Pushed {
        if self.overflowed || self.items.len() >= MAX_WAITING_UTTERANCES {
            self.overflowed = true;
            return Pushed::LeftOut;
        }
        self.items.push_back(Queued::new(utterance));
        Pushed::Kept
    }
}

/// How many utterances from the front of `queue` are read in the next call (0 for an empty queue).
fn merge_len(queue: &VecDeque<Queued>) -> usize {
    let Some(first) = queue.front() else { return 0 };
    let mut total = first.secs();
    let mut end = first.end();
    let mut count = 1;
    for next in queue.iter().skip(1) {
        let with_next = total + MERGE_GAP_SECS + next.secs();
        if next.start - end > MERGE_MAX_PAUSE_SECS || with_next > MERGE_MAX_SECS {
            break;
        }
        total = with_next;
        end = next.end();
        count += 1;
    }
    count
}

/// How many calls it takes to read everything in `queue` when waiting utterances are read together.
fn merged_call_count(queue: &VecDeque<Queued>) -> usize {
    let mut rest: VecDeque<(f64, f64, f64)> = queue.iter().map(|q| (q.start, q.end(), q.secs())).collect();
    let mut calls = 0;
    while let Some((_, first_end, first_secs)) = rest.front().copied() {
        let (mut total, mut end, mut taken) = (first_secs, first_end, 1);
        for &(start, next_end, secs) in rest.iter().skip(1) {
            let with_next = total + MERGE_GAP_SECS + secs;
            if start - end > MERGE_MAX_PAUSE_SECS || with_next > MERGE_MAX_SECS {
                break;
            }
            total = with_next;
            end = next_end;
            taken += 1;
        }
        rest.drain(..taken);
        calls += 1;
    }
    calls
}

/// Several utterances as one, at the first one's start, with a short silence between them.
fn merge_queued(batch: Vec<Queued>) -> Option<Queued> {
    let mut items = batch.into_iter();
    let mut merged = items.next()?;
    let gap = vec![0.0f32; (MERGE_GAP_SECS * SAMPLE_RATE as f64) as usize];
    for next in items {
        merged.span = next.end() - merged.start;
        merged.samples.extend_from_slice(&gap);
        merged.samples.extend_from_slice(&next.samples);
    }
    Some(merged)
}

/// How long the calls that finished took, for the estimate of how long the queue needs.
#[derive(Default)]
struct Pace {
    calls: u64,
    millis: u64,
}

impl Pace {
    fn add(&mut self, took: Duration) {
        self.calls += 1;
        self.millis += took.as_millis() as u64;
    }
}

/// `Some((utterances waiting, seconds to read them))` when the queue would take longer than
/// [`FALLING_BEHIND_SECS`] to clear: live text has stopped being live.
fn falling_behind(waiting: usize, calls_left: usize, pace: &Pace) -> Option<(usize, u64)> {
    if pace.calls == 0 || waiting < 2 {
        return None;
    }
    let seconds = calls_left as f64 * (pace.millis as f64 / pace.calls as f64) / 1000.0;
    (seconds > FALLING_BEHIND_SECS).then(|| (waiting, seconds.round() as u64))
}

/// Puts an utterance in the backlog, and records why the take is partial when it did not fit.
fn take_in(backlog: &mut Backlog, utterance: Utterance, shared: &Shared, foreground: &ForegroundProbe) {
    if backlog.push(utterance) == Pushed::LeftOut {
        let detail = if foreground() { FELL_BEHIND_DETAIL } else { PAUSED_OUT_OF_VIEW_DETAIL };
        lock(&shared.failure).get_or_insert_with(|| detail.to_string());
    }
}

/// Takes in whatever else has arrived, so the cap holds while a long call is running instead of the
/// channel growing without a limit. Returns true once the sending side is gone (Stop).
fn take_in_arrived(
    rx: &Receiver<Utterance>,
    backlog: &mut Backlog,
    shared: &Shared,
    foreground: &ForegroundProbe,
) -> bool {
    loop {
        match rx.try_recv() {
            Ok(utterance) => take_in(backlog, utterance, shared, foreground),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => return true,
        }
    }
}

fn spawn_worker(
    transcriber: Arc<dyn Transcriber>,
    shared: Arc<Shared>,
    host: Arc<dyn Host>,
    foreground: ForegroundProbe,
) -> Worker {
    let (tx, rx) = mpsc::channel::<Utterance>();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("skjald-transcription".to_string())
        .spawn(move || {
            let mut sequence_id: u64 = 0;
            // Speech heard while the app was out of view, or while the engine was busy, oldest first.
            let mut backlog = Backlog::default();
            let mut pace = Pace::default();
            let mut warned = false;
            let mut closed = false;
            'work: loop {
                if shared.abandoned.load(Ordering::SeqCst) {
                    break;
                }
                match rx.recv_timeout(FOREGROUND_POLL) {
                    Ok(utterance) => take_in(&mut backlog, utterance, &shared, &foreground),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
                }
                closed |= take_in_arrived(&rx, &mut backlog, &shared, &foreground);
                while foreground() {
                    if shared.abandoned.load(Ordering::SeqCst) {
                        break 'work;
                    }
                    // What arrived during the last call counts against the cap before the next one starts.
                    closed |= take_in_arrived(&rx, &mut backlog, &shared, &foreground);
                    let merging = transcriber.merges_queued_speech();
                    let take = if merging { merge_len(&backlog.items) } else { backlog.items.len().min(1) };
                    let batch: Vec<Queued> = backlog.items.drain(..take).collect();
                    let Some(queued) = merge_queued(batch) else { break };
                    if shared.discarded.load(Ordering::SeqCst) {
                        continue;
                    }
                    let language = lock(&shared.language).clone();
                    let began = Instant::now();
                    match transcriber.transcribe(&queued.samples, language.as_deref()) {
                        Ok(lines) => {
                            pace.add(began.elapsed());
                            emit_lines(&host, &shared, queued.start, queued.span, lines, &mut sequence_id);
                            if !closed && !warned {
                                let calls_left =
                                    if merging { merged_call_count(&backlog.items) } else { backlog.items.len() };
                                if let Some((waiting, seconds)) = falling_behind(backlog.items.len(), calls_left, &pace) {
                                    warned = true;
                                    host.emit(FALLING_BEHIND_EVENT, json!({ "backlog": waiting, "est_seconds": seconds }));
                                }
                            }
                        }
                        // The app went out of view a moment before the flag said so: the GPU refused.
                        // Keep the speech and try again once the app is back (unless Stop is waiting).
                        Err(e) if !closed && crate::foreground::is_gpu_refusal(&e) => {
                            backlog.items.push_front(queued);
                            break;
                        }
                        Err(e) => {
                            lock(&shared.failure)
                                .get_or_insert_with(|| format!("The transcriber stopped with an error: {}", trimmed(&e)));
                            host.emit(
                                "transcription-error",
                                json!({ "error": e, "userMessage": "Transcription hit an error.", "actionable": false }),
                            );
                        }
                    }
                }
                if closed {
                    // Stopped while still out of view: what is left is not waited for (Stop would hang
                    // behind a locked screen). The take is saved partial and the rest is read later.
                    if !backlog.items.is_empty() {
                        lock(&shared.failure).get_or_insert_with(|| PAUSED_OUT_OF_VIEW_DETAIL.to_string());
                    }
                    break;
                }
            }
            let _ = done_tx.send(());
        })
        .expect("spawn the transcription thread");
    Worker { tx, done: done_rx }
}

fn trimmed(detail: &str) -> String {
    let detail = detail.trim();
    if detail.chars().count() <= 200 {
        return detail.to_string();
    }
    let cut: String = detail.chars().take(200).collect();
    format!("{}…", cut.trim_end())
}

/// One line per returned item. An engine that splits an utterance gives no per-line timing here,
/// so the utterance's span is shared out by length of text.
fn emit_lines(
    host: &Arc<dyn Host>,
    shared: &Shared,
    start: f64,
    span: f64,
    lines: Vec<TranscribedLine>,
    sequence_id: &mut u64,
) {
    let lines: Vec<TranscribedLine> = lines.into_iter().filter(|l| !l.text.trim().is_empty()).collect();
    let total: usize = lines.iter().map(|l| l.text.chars().count()).sum::<usize>().max(1);
    let mut cursor = start;
    for line in lines {
        let share = span * line.text.chars().count() as f64 / total as f64;
        let (start, end) = (cursor, cursor + share);
        cursor = end;
        let text = line.text.trim().to_string();
        let timestamp = wall_clock_stamp();
        if let Some(engine) = line.engine.as_deref() {
            let mut engines = lock(&shared.engines);
            if !engines.iter().any(|e| e == engine) {
                engines.push(engine.to_string());
            }
        }
        if let Some(code) = line.language.as_deref() {
            let mut heard = lock(&shared.heard);
            let code = code.to_lowercase();
            if !heard.contains(&code) && heard.len() < MAX_HEARD {
                heard.push(code);
            }
        }
        lock(&shared.lines).push(SavedLine {
            text: text.clone(),
            timestamp: timestamp.clone(),
            audio_start_time: start,
            audio_end_time: end,
            duration: end - start,
            confidence: line.confidence,
            uncertain_word: line.uncertain_word.clone(),
            uncertain_start: line.uncertain_start,
            uncertain_end: line.uncertain_end,
        });
        // Beside the audio at once: a kill before Stop keeps what was read.
        journal_lines(shared);
        host.emit(
            "transcript-update",
            json!({
                "text": text,
                "timestamp": timestamp,
                "source": "Audio",
                "sequence_id": *sequence_id,
                "chunk_start_time": start,
                "is_partial": false,
                "confidence": line.confidence,
                "uncertain_word": line.uncertain_word,
                "uncertain_start": line.uncertain_start,
                "uncertain_end": line.uncertain_end,
                "audio_start_time": start,
                "audio_end_time": end,
                "duration": end - start,
                "language": line.language,
            }),
        );
        *sequence_id += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use std::sync::Mutex as StdMutex;

    struct TestHost {
        dir: PathBuf,
        events: StdMutex<Vec<(String, serde_json::Value)>>,
    }
    impl Host for TestHost {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }
        fn app_data_dir(&self) -> PathBuf {
            self.dir.clone()
        }
    }
    impl TestHost {
        fn names(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
        }
        fn count(&self, name: &str) -> usize {
            self.names().iter().filter(|n| n.as_str() == name).count()
        }
    }

    /// "Hears" every utterance as the same words.
    struct Echo;
    impl Transcriber for Echo {
        fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
            Ok(vec![TranscribedLine {
                text: format!("heard {} samples", samples.len()),
                confidence: Some(0.9),
                language: language.map(str::to_string).or(Some("da".into())),
                ..Default::default()
            }])
        }
    }
    struct Broken;
    impl Transcriber for Broken {
        fn transcribe(&self, _: &[f32], _: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
            Err("model exploded".into())
        }
    }

    fn speech(seconds: f64) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize).map(|i| 0.2 * (i as f32 * 0.3).sin()).collect()
    }
    fn quiet(seconds: f64) -> Vec<f32> {
        vec![0.0; (seconds * 16_000.0) as usize]
    }

    async fn engine() -> (RecordingEngine, Arc<TestHost>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let host = Arc::new(TestHost { dir: dir.path().to_path_buf(), events: StdMutex::new(Vec::new()) });
        let e = RecordingEngine::new(host.clone(), test_pool().await);
        e.set_transcriber(Some(Arc::new(Echo)));
        (e, host, dir)
    }

    fn start(e: &RecordingEngine) {
        e.start(StartOptions { title: "Standup".into() }).unwrap();
    }

    fn feed_phrase(e: &RecordingEngine) {
        e.push_audio(&speech(2.0));
        e.push_audio(&quiet(1.5));
    }

    #[tokio::test]
    async fn a_recording_is_written_transcribed_and_saved() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, host, dir) = engine().await;
        start(&e);
        feed_phrase(&e);
        e.add_marker(1.5);
        e.add_note(2.0, "ask about price");
        let out = e.stop().await.unwrap();
        let id = out.meeting_id.expect("saved");
        assert!(!out.discarded);
        assert!((out.duration - 3.5).abs() < 0.01);
        let folder = PathBuf::from(out.folder_path.unwrap());
        assert!(folder.starts_with(dir.path().join(RECORDINGS_DIR)));
        let seconds = crate::partial::probe_audio_duration(&folder.join(AUDIO_FILE)).unwrap();
        assert!((seconds - 3.5).abs() < 0.05, "got {seconds}");
        assert!(!folder.join(JOURNAL_FILE).exists(), "the journal is retired once saved");
        assert!(!folder.join(line_journal::LINES_FILE).exists(), "the line journal is retired once saved");

        let (title, lines): (String, i64) = sqlx::query_as(
            "SELECT m.title, (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = m.id) FROM meetings m WHERE m.id = ?",
        )
        .bind(&id)
        .fetch_one(&e.pool)
        .await
        .unwrap();
        assert_eq!((title.as_str(), lines), ("Standup", 1));
        let extras = crate::database::repositories::recording_extras::RecordingExtrasRepository::load(&e.pool, &id)
            .await
            .unwrap();
        assert_eq!(extras.markers.len(), 1);
        assert_eq!(extras.notes[0].text, "ask about price");

        let names = host.names();
        for expected in ["recording-starting", "recording-started", "transcript-update", "recording-shutdown-progress", "recording-stopped"] {
            assert!(names.contains(&expected.to_string()), "missing {expected}: {names:?}");
        }
        assert_eq!(e.state(), RecordingState::idle());
    }

    #[tokio::test]
    async fn transcript_updates_carry_the_tauri_payload() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, host, _dir) = engine().await;
        start(&e);
        feed_phrase(&e);
        e.stop().await.unwrap();
        let events = host.events.lock().unwrap();
        let (_, p) = events.iter().find(|(n, _)| n == "transcript-update").unwrap();
        for key in [
            "text", "timestamp", "source", "sequence_id", "chunk_start_time", "is_partial", "confidence",
            "audio_start_time", "audio_end_time", "duration",
        ] {
            assert!(p.get(key).is_some(), "missing {key}");
        }
        assert_eq!(p["source"], "Audio");
        assert_eq!(p["is_partial"], false);
    }

    #[tokio::test]
    async fn pausing_stops_the_clock_and_the_audio() {
        let (e, host, _dir) = engine().await;
        start(&e);
        e.push_audio(&quiet(2.0));
        e.pause().unwrap();
        assert!(e.state().is_paused);
        e.push_audio(&quiet(5.0));
        assert!((e.state().active_duration - 2.0).abs() < 0.01);
        e.resume().unwrap();
        e.push_audio(&quiet(1.0));
        assert!((e.state().active_duration - 3.0).abs() < 0.01);
        assert_eq!((host.count("recording-paused"), host.count("recording-resumed")), (1, 1));
    }

    #[tokio::test]
    async fn a_failed_write_is_reported_once_and_the_clock_stops() {
        let (e, host, dir) = engine().await;
        start(&e);
        // The folder cannot be made: a plain file sits where the recordings folder should be.
        let base = dir.path().join(RECORDINGS_DIR);
        let _ = std::fs::remove_dir_all(&base);
        std::fs::write(&base, b"in the way").unwrap();
        e.push_audio(&quiet(1.0));
        let after_failure = e.state().active_duration;
        e.push_audio(&quiet(3.0));
        e.push_audio(&quiet(3.0));
        assert_eq!(host.count("recording-write-failed"), 1, "told once: {:?}", host.names());
        let events = host.events.lock().unwrap();
        let (_, payload) = events.iter().find(|(n, _)| n == "recording-write-failed").unwrap();
        assert_eq!(payload["reason"], WRITE_FAILED_OTHER);
        drop(events);
        assert!((e.state().active_duration - after_failure).abs() < 0.001, "the clock stands still after the failure");
    }

    #[cfg(unix)]
    #[test]
    fn a_full_disk_is_told_apart_from_other_write_errors() {
        assert_eq!(write_failure_reason(&std::io::Error::from_raw_os_error(28)), WRITE_FAILED_DISK_FULL);
        assert_eq!(write_failure_reason(&std::io::Error::from_raw_os_error(13)), WRITE_FAILED_OTHER);
        assert_eq!(write_failure_reason(&std::io::Error::new(std::io::ErrorKind::Other, "x")), WRITE_FAILED_OTHER);
    }

    #[tokio::test]
    async fn a_second_start_is_refused() {
        let (e, _h, _d) = engine().await;
        start(&e);
        assert!(e.start(StartOptions::default()).is_err());
    }

    #[tokio::test]
    async fn a_held_take_writes_nothing_until_released() {
        let (e, _h, dir) = engine().await;
        e.arm_hold(true);
        start(&e);
        e.push_audio(&speech(2.0));
        e.add_marker(1.0);
        assert!(e.persistence_state().held);
        assert!(!dir.path().join(RECORDINGS_DIR).exists(), "no folder, no file, no journal before consent");

        let flushed = e.release_hold().unwrap();
        assert!((flushed - 2.0).abs() < 0.01);
        assert!(!e.persistence_state().held);
        let folder = std::fs::read_dir(dir.path().join(RECORDINGS_DIR)).unwrap().next().unwrap().unwrap().path();
        assert!(folder.join(AUDIO_FILE).exists());
        assert!(folder.join(JOURNAL_FILE).exists(), "the marker made while held is mirrored on release");

        e.push_audio(&quiet(1.0));
        let out = e.stop().await.unwrap();
        assert!(out.meeting_id.is_some());
        let seconds = crate::partial::probe_audio_duration(&PathBuf::from(out.folder_path.unwrap()).join(AUDIO_FILE)).unwrap();
        assert!((seconds - 3.0).abs() < 0.05, "held audio comes first, in order: {seconds}");
    }

    #[tokio::test]
    async fn a_discarded_take_keeps_nothing() {
        let (e, _h, dir) = engine().await;
        e.arm_hold(true);
        start(&e);
        feed_phrase(&e);
        e.add_marker(1.0);
        e.discard();
        e.push_audio(&speech(1.0));
        let out = e.stop().await.unwrap();
        assert!(out.discarded && out.meeting_id.is_none());
        let meetings: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings").fetch_one(&e.pool).await.unwrap();
        assert_eq!(meetings.0, 0);
        assert!(!dir.path().join(RECORDINGS_DIR).exists() || std::fs::read_dir(dir.path().join(RECORDINGS_DIR)).unwrap().count() == 0);
    }

    #[tokio::test]
    async fn stopping_while_still_held_counts_as_not_agreed() {
        let (e, _h, _d) = engine().await;
        e.arm_hold(true);
        start(&e);
        feed_phrase(&e);
        let out = e.stop().await.unwrap();
        assert!(out.discarded);
    }

    #[tokio::test]
    async fn the_hold_is_armed_for_one_start_only() {
        let (e, _h, _d) = engine().await;
        e.arm_hold(true);
        start(&e);
        e.stop().await.unwrap();
        start(&e);
        assert!(!e.persistence_state().held, "the second take is not held");
    }

    #[tokio::test]
    async fn the_hold_cap_drops_the_take_and_says_so_once() {
        let (e, host, _d) = engine().await;
        e.arm_hold(true);
        start(&e);
        for _ in 0..61 {
            e.push_audio(&quiet(10.0));
        }
        e.push_audio(&quiet(10.0));
        assert_eq!(host.count("recording-persistence-hold-overflow"), 1);
        assert_eq!(e.persistence_state().state, super::super::gate::HoldState::Overflowed);
        let out = e.stop().await.unwrap();
        assert!(out.discarded);
    }

    #[tokio::test]
    async fn the_meeting_language_reaches_the_transcriber_and_is_validated() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, _h, _d) = engine().await;
        start(&e);
        assert!(e.set_language(Some("sv".into())).is_err());
        e.set_language(Some("de".into())).unwrap();
        assert_eq!(e.state().language.as_deref(), Some("de"));
        feed_phrase(&e);
        e.set_language(Some("auto".into())).unwrap();
        assert_eq!(e.state().language, None);
        let out = e.stop().await.unwrap();
        let (text,): (String,) = sqlx::query_as("SELECT transcript FROM transcripts WHERE meeting_id = ?")
            .bind(out.meeting_id.unwrap())
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert!(text.starts_with("heard "));
        assert!(e.set_language(Some("da".into())).is_err(), "no recording in progress");
    }

    /// Two engines behind the router, told apart by what they write and counted by the audio they were given.
    struct Reader {
        provider: &'static str,
        code: &'static str,
        samples: StdMutex<Vec<usize>>,
    }
    impl crate::engines::routing::SpeechEngine for Reader {
        fn transcribe(&self, samples: &[f32], _language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
            self.samples.lock().unwrap().push(samples.len());
            Ok(vec![TranscribedLine {
                text: format!("{} read {} samples", self.provider, samples.len()),
                language: Some(self.code.to_string()),
                ..Default::default()
            }])
        }
        fn unload(&self) -> bool {
            false
        }
        fn is_loaded(&self) -> bool {
            true
        }
        fn load(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("timed out waiting for {what}");
    }

    #[tokio::test]
    async fn a_take_that_changes_language_is_read_by_both_engines_and_the_meeting_says_so() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        use crate::engines::routing::{Engine, Router, SpeechEngine};
        let whisper = Arc::new(Reader { provider: "whisper", code: "en", samples: StdMutex::new(Vec::new()) });
        let hviske = Arc::new(Reader { provider: "hviske", code: "da", samples: StdMutex::new(Vec::new()) });
        let router = Router::new();
        router.set_engine(Engine::Whisper, Some(whisper.clone() as Arc<dyn SpeechEngine>));
        router.set_engine(Engine::Hviske, Some(hviske.clone() as Arc<dyn SpeechEngine>));
        let (e, _host, _dir) = engine().await;
        e.set_transcriber(Some(router.clone()));
        start(&e);
        e.set_language(Some("en".into())).unwrap();
        feed_phrase(&e);
        wait_for("the English utterance", || whisper.samples.lock().unwrap().len() == 1);
        // The language changes between two utterances: the first is already read, the next goes to the other engine.
        e.set_language(Some("da".into())).unwrap();
        feed_phrase(&e);
        wait_for("the Danish utterance", || hviske.samples.lock().unwrap().len() == 1);
        feed_phrase(&e);
        wait_for("the second Danish utterance", || hviske.samples.lock().unwrap().len() == 2);
        let out = e.stop().await.unwrap();
        let id = out.meeting_id.unwrap();

        // Every utterance was read once, by one engine, whole.
        let (w, h) = (whisper.samples.lock().unwrap().clone(), hviske.samples.lock().unwrap().clone());
        assert_eq!((w.len(), h.len()), (1, 2));
        let texts: Vec<(String,)> = sqlx::query_as("SELECT transcript FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time")
            .bind(&id)
            .fetch_all(&e.pool)
            .await
            .unwrap();
        let texts: Vec<String> = texts.into_iter().map(|t| t.0).collect();
        assert_eq!(texts.len(), 3, "no utterance lost or doubled: {texts:?}");
        assert!(texts[0].starts_with("whisper read"));
        assert!(texts[1].starts_with("hviske read") && texts[2].starts_with("hviske read"));
        assert!(w.iter().chain(h.iter()).all(|n| *n > 16_000), "each engine was handed a whole phrase, not a fragment");

        // And the meeting remembers who read it.
        let (engines, language): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT transcription_engines, transcription_language FROM meetings WHERE id = ?")
                .bind(&id)
                .fetch_one(&e.pool)
                .await
                .unwrap();
        assert_eq!(engines.as_deref(), Some("localWhisper,hviske"));
        assert_eq!(language.as_deref(), Some("en,da"));
    }

    #[tokio::test]
    async fn a_take_read_by_a_plain_transcriber_records_no_engine() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, _h, _d) = engine().await;
        start(&e);
        feed_phrase(&e);
        let out = e.stop().await.unwrap();
        let (engines, language): (Option<String>, Option<String>) =
            sqlx::query_as("SELECT transcription_engines, transcription_language FROM meetings WHERE id = ?")
                .bind(out.meeting_id.unwrap())
                .fetch_one(&e.pool)
                .await
                .unwrap();
        assert_eq!(engines, None, "an engine that does not say leaves the column empty, as before");
        assert_eq!(language.as_deref(), Some("da"), "the language that was heard");
    }

    #[tokio::test]
    async fn heard_languages_are_listed_in_order_first_heard() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, _h, _d) = engine().await;
        start(&e);
        feed_phrase(&e);
        // The worker is asynchronous; give it a moment.
        for _ in 0..100 {
            if !e.state().heard_languages.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(e.state().heard_languages, vec!["da".to_string()]);
        assert!(e.state().latest_line.starts_with("heard "));
        e.stop().await.unwrap();
    }

    #[tokio::test]
    async fn an_engine_that_fails_leaves_the_reason_and_the_session_partial() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, host, _d) = engine().await;
        e.set_transcriber(Some(Arc::new(Broken)));
        start(&e);
        feed_phrase(&e);
        // Long enough that what was not transcribed counts as a gap (more than 10 s).
        e.push_audio(&quiet(12.0));
        let out = e.stop().await.unwrap();
        let id = out.meeting_id.unwrap();
        assert_eq!(host.count("transcription-error"), 1);
        let (reason,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = ?")
            .bind(&id)
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert_eq!(reason.as_deref(), Some("The transcriber stopped with an error: model exploded"));
        // Audio exists and no line covers it: the Processing screen offers "Transcribe the rest".
        let info = crate::processing::get_processing_info(&e.pool, &id).await.unwrap();
        assert!(info.partial, "{info:?}");
    }

    /// An engine whose app can be sent out of view and back.
    async fn engine_with_foreground() -> (RecordingEngine, Arc<AtomicBool>, tempfile::TempDir) {
        let (mut e, _host, dir) = engine().await;
        let front = Arc::new(AtomicBool::new(true));
        let probe = front.clone();
        e.set_foreground_probe(move || probe.load(Ordering::SeqCst));
        (e, front, dir)
    }

    #[tokio::test]
    async fn speech_heard_while_the_app_is_out_of_view_is_read_when_it_returns() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, front, _d) = engine_with_foreground().await;
        start(&e);
        feed_phrase(&e);
        wait_for("the first line", || e.state().line_count == 1);
        // The phone locks: two more phrases are spoken.
        front.store(false, Ordering::SeqCst);
        feed_phrase(&e);
        feed_phrase(&e);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(e.state().line_count, 1, "nothing is read while the app is out of view");
        // Unlocked again: the queue is read in order without anyone pressing Stop.
        front.store(true, Ordering::SeqCst);
        wait_for("the queued lines", || e.state().line_count == 3);
        let out = e.stop().await.unwrap();
        let id = out.meeting_id.unwrap();
        let (lines, reason): (i64, Option<String>) = sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM transcripts t WHERE t.meeting_id = m.id), m.transcription_error FROM meetings m WHERE m.id = ?",
        )
        .bind(&id)
        .fetch_one(&e.pool)
        .await
        .unwrap();
        assert_eq!(lines, 3);
        assert_eq!(reason, None);
    }

    #[tokio::test]
    async fn a_take_stopped_while_out_of_view_is_saved_partial_without_waiting() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, front, _d) = engine_with_foreground().await;
        start(&e);
        front.store(false, Ordering::SeqCst);
        feed_phrase(&e);
        // Long enough that what was not transcribed counts as a gap (more than 10 s).
        e.push_audio(&quiet(12.0));
        let out = e.stop().await.unwrap();
        let id = out.meeting_id.unwrap();
        let (reason,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = ?")
            .bind(&id)
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert_eq!(reason.as_deref(), Some(PAUSED_OUT_OF_VIEW_DETAIL));
        let info = crate::processing::get_processing_info(&e.pool, &id).await.unwrap();
        assert!(info.partial, "{info:?}");
    }

    /// Counts the calls it gets and what each one heard, and can be told to read waiting speech together.
    struct Counting {
        merge: bool,
        calls: StdMutex<Vec<usize>>,
    }
    impl Transcriber for Counting {
        fn merges_queued_speech(&self) -> bool {
            self.merge
        }
        fn transcribe(&self, samples: &[f32], _: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
            self.calls.lock().unwrap().push(samples.len());
            Ok(vec![TranscribedLine { text: format!("heard {} samples", samples.len()), ..Default::default() }])
        }
    }

    #[tokio::test]
    async fn each_line_is_kept_beside_the_audio_so_a_kill_loses_none() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, host, _dir) = engine().await;
        start(&e);
        feed_phrase(&e);
        let folder = e.active_folder().unwrap();
        wait_for("the line to be journaled", || line_journal::read_from(&folder).len() == 1);

        // The app is killed: nothing runs Stop. A new launch finds the take and its words.
        let revived = RecordingEngine::new(host.clone(), e.pool.clone());
        let found = revived.recoverable_takes().await;
        assert_eq!(found.len(), 1, "{found:?}");
        let id = revived.recover_take(&found[0].id).await.unwrap();
        let texts: Vec<(String,)> = sqlx::query_as("SELECT transcript FROM transcripts WHERE meeting_id = ?")
            .bind(&id)
            .fetch_all(&e.pool)
            .await
            .unwrap();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].0.starts_with("heard "), "{texts:?}");
        assert!(!folder.join(line_journal::LINES_FILE).exists());
    }

    #[tokio::test]
    async fn lines_read_while_the_take_is_held_reach_the_disk_only_once_consent_is_given() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, _host, _dir) = engine().await;
        e.arm_hold(true);
        start(&e);
        feed_phrase(&e);
        wait_for("the line", || e.state().line_count == 1);
        std::thread::sleep(Duration::from_millis(200));
        let folder = e.active_folder().unwrap();
        assert!(!folder.exists(), "nothing is written before everyone agrees");
        e.release_hold().unwrap();
        assert_eq!(line_journal::read_from(&folder).len(), 1, "what was read while held is written on release");
        feed_phrase(&e);
        wait_for("the journal to follow", || line_journal::read_from(&folder).len() == 2);
    }

    #[tokio::test]
    async fn a_discarded_take_leaves_no_lines_behind() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, _host, _dir) = engine().await;
        start(&e);
        feed_phrase(&e);
        let folder = e.active_folder().unwrap();
        wait_for("the line to be journaled", || line_journal::read_from(&folder).len() == 1);
        e.discard();
        assert!(!folder.exists());
        feed_phrase(&e);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!folder.exists(), "nothing is written after the take was thrown away");
    }

    #[tokio::test]
    async fn speech_that_is_already_waiting_is_read_together_when_the_engine_asks_for_it() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (mut e, _h, _d) = engine().await;
        let front = Arc::new(AtomicBool::new(true));
        let probe = front.clone();
        e.set_foreground_probe(move || probe.load(Ordering::SeqCst));
        let reader = Arc::new(Counting { merge: true, calls: StdMutex::new(Vec::new()) });
        e.set_transcriber(Some(reader.clone()));
        start(&e);
        front.store(false, Ordering::SeqCst);
        for _ in 0..4 {
            feed_phrase(&e);
        }
        std::thread::sleep(Duration::from_millis(600));
        front.store(true, Ordering::SeqCst);
        wait_for("the queue to be read", || e.state().line_count >= 1);
        std::thread::sleep(Duration::from_millis(400));
        let calls = reader.calls.lock().unwrap().clone();
        assert!(calls.len() < 4, "four waiting utterances took {} calls", calls.len());
        // Nothing is lost on the way: every sample (plus the short silence between) was heard once.
        let heard: usize = calls.iter().sum();
        assert!(heard >= 4 * 2 * 16_000, "heard {heard} samples");
        let out = e.stop().await.unwrap();
        let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
            .bind(out.meeting_id.unwrap())
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert_eq!(n as usize, calls.len());
    }

    #[tokio::test]
    async fn waiting_speech_is_read_one_utterance_at_a_time_unless_the_engine_asks() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (mut e, _h, _d) = engine().await;
        let front = Arc::new(AtomicBool::new(true));
        let probe = front.clone();
        e.set_foreground_probe(move || probe.load(Ordering::SeqCst));
        let reader = Arc::new(Counting { merge: false, calls: StdMutex::new(Vec::new()) });
        e.set_transcriber(Some(reader.clone()));
        start(&e);
        front.store(false, Ordering::SeqCst);
        for _ in 0..3 {
            feed_phrase(&e);
        }
        std::thread::sleep(Duration::from_millis(600));
        front.store(true, Ordering::SeqCst);
        wait_for("the queue to be read", || e.state().line_count == 3);
        assert_eq!(reader.calls.lock().unwrap().len(), 3);
    }

    fn queued(start: f64, secs: f64) -> Queued {
        Queued { start, span: secs, samples: vec![0.0; (secs * SAMPLE_RATE as f64) as usize] }
    }

    fn queue_of(items: Vec<Queued>) -> VecDeque<Queued> {
        items.into_iter().collect()
    }

    #[test]
    fn utterances_merge_up_to_one_window_and_not_across_a_long_pause() {
        assert_eq!(merge_len(&VecDeque::new()), 0);
        assert_eq!(merge_len(&queue_of(vec![queued(0.0, 5.0)])), 1);
        // Three short ones close together share a call.
        assert_eq!(merge_len(&queue_of(vec![queued(0.0, 5.0), queued(5.5, 5.0), queued(11.0, 5.0)])), 3);
        // The window is 28 s: 10 + 0.3 + 10 + 0.3 + 10 does not fit.
        assert_eq!(merge_len(&queue_of(vec![queued(0.0, 10.0), queued(10.5, 10.0), queued(21.0, 10.0)])), 2);
        // A pause of more than 4 s is a new turn.
        assert_eq!(merge_len(&queue_of(vec![queued(0.0, 3.0), queued(10.0, 3.0)])), 1);
        // 25 s (the longest an utterance gets) leaves no room for a second one.
        assert_eq!(merge_len(&queue_of(vec![queued(0.0, 25.0), queued(25.5, 4.0)])), 1);
    }

    #[test]
    fn the_calls_it_takes_to_clear_a_queue_follow_the_same_rule() {
        let q = queue_of(vec![queued(0.0, 10.0), queued(10.5, 10.0), queued(21.0, 10.0), queued(40.0, 2.0)]);
        // [10 + 10], [10], [2] (the last one is 9 s after the one before it).
        assert_eq!(merged_call_count(&q), 3);
        assert_eq!(merged_call_count(&VecDeque::new()), 0);
    }

    #[test]
    fn merged_speech_keeps_the_recording_time_it_covered() {
        let merged = merge_queued(vec![queued(10.0, 3.0), queued(14.0, 2.0)]).unwrap();
        assert_eq!(merged.start, 10.0);
        assert!((merged.span - 6.0).abs() < 1e-9, "from 10 s to 16 s, got {}", merged.span);
        let gap = (MERGE_GAP_SECS * SAMPLE_RATE as f64) as usize;
        assert_eq!(merged.samples.len(), 3 * SAMPLE_RATE + gap + 2 * SAMPLE_RATE);
        assert!(merge_queued(Vec::new()).is_none());
    }

    #[test]
    fn the_backlog_stops_at_the_cap_and_leaves_out_everything_after() {
        let mut backlog = Backlog::default();
        let one = || Utterance { start: 0.0, samples: vec![0.0; 16_000] };
        for _ in 0..MAX_WAITING_UTTERANCES {
            assert_eq!(backlog.push(one()), Pushed::Kept);
        }
        assert_eq!(backlog.push(one()), Pushed::LeftOut);
        // Even after room opens up: no gap in the middle of the take.
        backlog.items.pop_front();
        assert_eq!(backlog.push(one()), Pushed::LeftOut);
        assert_eq!(backlog.items.len(), MAX_WAITING_UTTERANCES - 1);
    }

    #[test]
    fn falling_behind_needs_a_timed_call_two_waiting_and_more_than_thirty_seconds_of_work() {
        let pace = |calls, millis| Pace { calls, millis };
        // No call has finished yet: nothing to estimate from.
        assert_eq!(falling_behind(10, 10, &pace(0, 0)), None);
        // One waiting is not a backlog.
        assert_eq!(falling_behind(1, 1, &pace(2, 100_000)), None);
        // 5 calls at 4 s each is 20 s: still live enough.
        assert_eq!(falling_behind(5, 5, &pace(3, 12_000)), None);
        // 10 calls at 4 s each is 40 s.
        assert_eq!(falling_behind(12, 10, &pace(3, 12_000)), Some((12, 40)));
        // Reading waiting speech together means fewer calls, so a shorter wait.
        assert_eq!(falling_behind(12, 4, &pace(3, 12_000)), None);
    }

    #[test]
    fn a_leftover_says_whether_the_app_was_out_of_view_or_the_engine_too_slow() {
        let shared = Shared::default();
        let mut backlog = Backlog::default();
        backlog.overflowed = true;
        let one = Utterance { start: 0.0, samples: vec![0.0; 16_000] };
        let in_front: ForegroundProbe = Arc::new(|| true);
        take_in(&mut backlog, one, &shared, &in_front);
        assert_eq!(lock(&shared.failure).as_deref(), Some(FELL_BEHIND_DETAIL));

        let shared = Shared::default();
        let out_of_view: ForegroundProbe = Arc::new(|| false);
        take_in(&mut backlog, Utterance { start: 0.0, samples: vec![0.0; 16_000] }, &shared, &out_of_view);
        assert_eq!(lock(&shared.failure).as_deref(), Some(PAUSED_OUT_OF_VIEW_DETAIL));
    }

    #[tokio::test]
    async fn the_queue_is_capped_and_nothing_after_the_cap_is_read() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let (e, front, _d) = engine_with_foreground().await;
        start(&e);
        front.store(false, Ordering::SeqCst);
        for _ in 0..(MAX_WAITING_UTTERANCES + 3) {
            feed_phrase(&e);
        }
        std::thread::sleep(Duration::from_millis(800));
        front.store(true, Ordering::SeqCst);
        wait_for("the queue to be read", || e.state().line_count == MAX_WAITING_UTTERANCES);
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(e.state().line_count, MAX_WAITING_UTTERANCES, "the utterances past the cap stay unread");
        let out = e.stop().await.unwrap();
        let (reason,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = ?")
            .bind(out.meeting_id.unwrap())
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert_eq!(reason.as_deref(), Some(PAUSED_OUT_OF_VIEW_DETAIL));
    }

    #[tokio::test]
    async fn without_an_engine_the_take_is_still_kept_and_says_why() {
        let (e, host, _d) = engine().await;
        e.set_transcriber(None);
        start(&e);
        feed_phrase(&e);
        let out = e.stop().await.unwrap();
        assert!(out.meeting_id.is_some());
        assert_eq!(host.count("transcription-error"), 1);
        let (reason,): (Option<String>,) = sqlx::query_as("SELECT transcription_error FROM meetings WHERE id = ?")
            .bind(out.meeting_id.unwrap())
            .fetch_one(&e.pool)
            .await
            .unwrap();
        assert!(reason.unwrap().starts_with("The transcriber could not be started"));
    }

    #[tokio::test]
    async fn consent_gaps_and_the_calendar_event_are_saved_with_the_take() {
        let (e, _h, _d) = engine().await;
        start(&e);
        e.set_consent_record(ConsentRecord {
            announced_at: "2026-10-01T10:00:00Z".into(),
            region: "DE".into(),
            language: "de".into(),
            wording: "Ich zeichne dieses Gespräch auf.".into(),
            strict: true,
            participants: vec![],
        });
        e.add_gap(30.0, 12.0, "call");
        e.set_calendar_event(CalendarEventLink::parse("evt-7", "apple"));
        feed_phrase(&e);
        let id = e.stop().await.unwrap().meeting_id.unwrap();
        let extras = crate::database::repositories::recording_extras::RecordingExtrasRepository::load(&e.pool, &id)
            .await
            .unwrap();
        assert_eq!(extras.consent.unwrap().region, "DE");
        assert_eq!(extras.gaps.len(), 1);
        assert_eq!(CalendarEventLink::load(&e.pool, &id).await.unwrap().unwrap().id, "evt-7");
    }

    #[tokio::test]
    async fn audio_after_stop_or_before_start_is_ignored() {
        let (e, _h, _d) = engine().await;
        e.push_audio(&speech(1.0));
        assert_eq!(e.state(), RecordingState::idle());
        assert!(e.pause().is_err());
        assert!(e.stop().await.is_err());
    }

    #[test]
    fn folder_names_are_safe_and_unique() {
        assert_eq!(sanitize_filename(" Q3 / plan: v2? "), "Q3 _ plan_ v2_");
    }
}
