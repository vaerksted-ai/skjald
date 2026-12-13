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
//!   [`Transcriber`], on its own thread, emitting `transcript-update` like the Tauri worker;
//! * **stop**: drains the transcriber, finishes the file and saves the meeting (`save.rs`).
//!
//! Events carry the Tauri app's names and payloads: `recording-starting`, `recording-started`,
//! `recording-paused`, `recording-resumed`, `recording-shutdown-progress`, `recording-stopped`,
//! `transcript-update`, `transcription-error`, `recording-persistence-hold-overflow`.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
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
/// How many utterances wait while the app is out of view (a phone locked mid-meeting). Whisper cannot run
/// there (no GPU in the background), so the speech is kept and read in order when the app returns. Past this
/// the rest of the take is left for "Transcribe the rest", so memory stays bounded and no gap opens in the middle.
const MAX_WAITING_UTTERANCES: usize = 30;
/// Why a take is partial when live text could not catch up.
pub const PAUSED_OUT_OF_VIEW_DETAIL: &str =
    "Live text paused while the app was out of view, so the rest of the take was not transcribed. The audio is kept: transcribe the rest to fill the gap.";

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
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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

    fn write(&mut self, samples: &[f32]) {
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
                    return;
                }
            }
        }
        if let Some(w) = self.writer.as_mut() {
            if let Err(e) = w.write_samples(samples) {
                log::error!("Could not write audio: {e}");
                return;
            }
            self.samples_since_flush += samples.len() as u64;
            if self.samples_since_flush >= FLUSH_EVERY_SAMPLES {
                self.samples_since_flush = 0;
                let _ = w.flush();
            }
        }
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
        let shared = Arc::new(Shared::default());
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
            folder: self.folder_for(&title, now),
            title,
            started_at: now,
            started: Instant::now(),
            paused_since: None,
            total_pause: Duration::ZERO,
            active_samples: 0,
            stopping: false,
            gate: hold.then(|| PersistenceGate::held_at(HOLD_CAP_SECONDS, SAMPLE_RATE)),
            overflow_reported: false,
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
        {
            let mut guard = lock(&self.inner);
            let Some(a) = guard.as_mut() else { return };
            if a.paused_since.is_some() || a.stopping || a.shared.discarded.load(Ordering::SeqCst) {
                return;
            }
            a.active_samples += samples.len() as u64;
            match a.gate.as_mut() {
                Some(gate) => match gate.offer(Pcm(samples.to_vec())) {
                    Offer::Pass(chunk) => a.write(&chunk.0),
                    Offer::Kept | Offer::Dropped => {}
                    Offer::Overflow => {
                        if !a.overflow_reported {
                            a.overflow_reported = true;
                            overflow = true;
                        }
                    }
                },
                None => a.write(samples),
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
        for chunk in chunks {
            a.write(&chunk.0);
        }
        a.mirror_journal();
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
            // Speech heard while the app was out of view, oldest first. Read when the app is back.
            let mut waiting: VecDeque<Utterance> = VecDeque::new();
            // Set once an utterance had to be left out: everything after it is left out too, so the
            // lines stay one unbroken run and "Transcribe the rest" can pick up where they end.
            let mut overflowed = false;
            let mut closed = false;
            loop {
                match rx.recv_timeout(FOREGROUND_POLL) {
                    Ok(utterance) => {
                        if overflowed || waiting.len() >= MAX_WAITING_UTTERANCES {
                            overflowed = true;
                            lock(&shared.failure).get_or_insert_with(|| PAUSED_OUT_OF_VIEW_DETAIL.to_string());
                        } else {
                            waiting.push_back(utterance);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
                }
                while foreground() {
                    let Some(utterance) = waiting.pop_front() else { break };
                    if shared.discarded.load(Ordering::SeqCst) {
                        continue;
                    }
                    let language = lock(&shared.language).clone();
                    match transcriber.transcribe(&utterance.samples, language.as_deref()) {
                        Ok(lines) => emit_lines(&host, &shared, &utterance, lines, &mut sequence_id),
                        // The app went out of view a moment before the flag said so: the GPU refused.
                        // Keep the speech and try again once the app is back (unless Stop is waiting).
                        Err(e) if !closed && crate::foreground::is_gpu_refusal(&e) => {
                            waiting.push_front(utterance);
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
                    if !waiting.is_empty() {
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
    utterance: &Utterance,
    lines: Vec<TranscribedLine>,
    sequence_id: &mut u64,
) {
    let lines: Vec<TranscribedLine> = lines.into_iter().filter(|l| !l.text.trim().is_empty()).collect();
    let total: usize = lines.iter().map(|l| l.text.chars().count()).sum::<usize>().max(1);
    let mut cursor = utterance.start;
    for line in lines {
        let share = utterance.duration() * line.text.chars().count() as f64 / total as f64;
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
        host.emit(
            "transcript-update",
            json!({
                "text": text,
                "timestamp": timestamp,
                "source": "Audio",
                "sequence_id": *sequence_id,
                "chunk_start_time": utterance.start,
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
