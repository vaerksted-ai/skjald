//! Recording and Processing, for Swift: start / pause / resume / stop, the consent gate, markers
//! and notes, the meeting language, and the registration point for a speech-to-text engine.
//!
//! Swift owns the microphone (AVAudioSession + AVAudioEngine) and pushes 16 kHz mono samples with
//! `recording_push_audio`; the core does everything else (see `skjald_core::recording::session`).
//! Events arrive through the `EventListener` with the Tauri app's names and payloads.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use skjald_core::database::repositories::recording_extras::{
    CalendarEventLink, ConsentParticipant as CoreParticipant, ConsentRecord as CoreConsent,
};
use skjald_core::recording::gate::HoldState;
use skjald_core::recording::{RecordingEngine, StartOptions, TranscribedLine, Transcriber};

use crate::{SkjaldCore, SkjaldError};

// ---- records ---------------------------------------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct PersistenceState {
    /// True while audio is being held in memory.
    pub held: bool,
    /// "held" | "released" | "discarded" | "overflowed".
    pub state: String,
    pub buffered_seconds: f64,
    pub cap_seconds: f64,
}

impl From<skjald_core::recording::gate::HoldStatus> for PersistenceState {
    fn from(s: skjald_core::recording::gate::HoldStatus) -> Self {
        PersistenceState {
            held: s.held,
            state: match s.state {
                HoldState::Held => "held",
                HoldState::Released => "released",
                HoldState::Discarded => "discarded",
                HoldState::Overflowed => "overflowed",
            }
            .to_string(),
            buffered_seconds: s.buffered_seconds,
            cap_seconds: s.cap_seconds,
        }
    }
}

/// What the recording screen needs, polled or read after an event.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RecordingStateRecord {
    pub is_recording: bool,
    pub is_paused: bool,
    pub stopping: bool,
    /// Seconds of audio recorded, pauses excluded: what the counter shows.
    pub active_duration: f64,
    pub recording_duration: f64,
    pub total_pause_duration: f64,
    pub title: Option<String>,
    pub marker_count: u64,
    pub note_count: u64,
    /// Language codes heard so far, in order first heard (at most three).
    pub heard_languages: Vec<String>,
    /// The last finished line, for the live caption.
    pub latest_line: String,
    pub line_count: u64,
    /// The meeting's chosen language; none is auto-detect.
    pub language: Option<String>,
    pub hold: PersistenceState,
}

impl From<skjald_core::recording::RecordingState> for RecordingStateRecord {
    fn from(s: skjald_core::recording::RecordingState) -> Self {
        RecordingStateRecord {
            is_recording: s.is_recording,
            is_paused: s.is_paused,
            stopping: s.stopping,
            active_duration: s.active_duration,
            recording_duration: s.recording_duration,
            total_pause_duration: s.total_pause_duration,
            title: s.title,
            marker_count: s.marker_count as u64,
            note_count: s.note_count as u64,
            heard_languages: s.heard_languages,
            latest_line: s.latest_line,
            line_count: s.line_count as u64,
            language: s.language,
            hold: s.hold.into(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StopResult {
    /// The saved session; none when the take was discarded.
    pub meeting_id: Option<String>,
    pub discarded: bool,
    pub folder_path: Option<String>,
    pub duration: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct ConsentParticipantRecord {
    pub name: String,
    pub agreed: bool,
}

/// The consent record kept with the session: who agreed (where everyone must), when, in which words.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConsentRecordInput {
    /// RFC3339.
    pub announced_at: String,
    pub region: String,
    pub language: String,
    pub wording: String,
    pub strict: bool,
    pub participants: Vec<ConsentParticipantRecord>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct StorageStatus {
    /// Bytes free where recordings are written; none when the system would not say.
    pub free_bytes: Option<u64>,
}

/// A take on disk that never reached Stop (the app was killed or crashed while recording).
#[derive(Debug, Clone, uniffi::Record)]
pub struct RecoverableTakeRecord {
    /// Pass to `recording_recover_take` / `recording_discard_take`.
    pub id: String,
    pub title: String,
    /// RFC3339.
    pub started_at: String,
    /// Seconds of audio that survived.
    pub saved_seconds: f64,
    pub markers: u64,
    pub notes: u64,
}

/// What replacing a WAV with its compact copy saved.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CompactedRecord {
    pub path: String,
    pub wav_bytes: u64,
    pub m4a_bytes: u64,
    pub seconds: f64,
}

// ---- the speech-to-text seam -----------------------------------------------------------------

#[derive(Debug, Clone, uniffi::Record)]
pub struct TranscribedLineRecord {
    pub text: String,
    /// 0..1; none when the engine gave no word probabilities.
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
    /// ISO 639-1 code the engine detected ("da", "en"), if it says.
    pub language: Option<String>,
}

/// Implemented in Swift by whatever runs the speech-to-text model. Called from a Rust thread, one
/// utterance at a time, never concurrently.
#[uniffi::export(with_foreign)]
pub trait TranscriptionEngine: Send + Sync {
    /// 16 kHz mono samples of one utterance. `language` is the meeting's chosen language
    /// ("da", "en", "de"); none is auto-detect. An empty list is silence or noise.
    fn transcribe(&self, samples: Vec<f32>, language: Option<String>) -> Result<Vec<TranscribedLineRecord>, SkjaldError>;
}

struct EngineAdapter(Arc<dyn TranscriptionEngine>);

impl Transcriber for EngineAdapter {
    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
        self.0
            .transcribe(samples.to_vec(), language.map(str::to_string))
            .map(|lines| {
                lines
                    .into_iter()
                    .map(|l| TranscribedLine {
                        text: l.text,
                        confidence: l.confidence,
                        uncertain_word: l.uncertain_word,
                        uncertain_start: l.uncertain_start,
                        uncertain_end: l.uncertain_end,
                        language: l.language,
                        engine: None,
                    })
                    .collect()
            })
            .map_err(|e| e.to_string())
    }
}

// ---- the engine, one per process ---------------------------------------------------------------

/// One engine per opened core (keyed by its host), created on first use. `SkjaldCore` has no
/// field for it (lib.rs is shared), and a take must keep its own pool and event listener.
static ENGINES: OnceLock<Mutex<HashMap<usize, Arc<RecordingEngine>>>> = OnceLock::new();

impl SkjaldCore {
    pub(crate) fn recording(&self) -> Arc<RecordingEngine> {
        let key = Arc::as_ptr(&self.host) as usize;
        let mut engines = ENGINES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        engines
            .entry(key)
            .or_insert_with(|| Arc::new(RecordingEngine::new(self.host.clone(), self.pool.clone())))
            .clone()
    }
}

fn failed(message: impl Into<String>) -> SkjaldError {
    SkjaldError::Failed { message: message.into() }
}

// ---- the calls ---------------------------------------------------------------------------------

#[uniffi::export]
impl SkjaldCore {
    /// Registers (or, with none, removes) the speech-to-text engine. Read when a recording starts.
    pub fn recording_set_transcription_engine(&self, engine: Option<Arc<dyn TranscriptionEngine>>) {
        self.recording().set_transcriber(engine.map(|e| Arc::new(EngineAdapter(e)) as Arc<dyn Transcriber>));
    }

    /// Arms a hold for the NEXT start (strict regions): the audio stays in memory, capped at ten
    /// minutes, and nothing reaches the disk until `recording_release_hold`.
    pub fn recording_arm_hold(&self, armed: bool) {
        self.recording().arm_hold(armed);
    }

    /// Starts a take. `title` is the calendar event's, or "Meeting - MMM d, HH:mm".
    pub fn recording_start(&self, title: String) -> Result<(), SkjaldError> {
        // Names from the last take must not reach this one.
        crate::speech::set_attendees(Vec::new());
        self.recording().start(StartOptions { title }).map_err(failed)
    }

    /// 16 kHz mono samples, as the microphone delivers them. Ignored while paused or idle.
    pub fn recording_push_audio(&self, samples: Vec<f32>) {
        self.recording().push_audio(&samples);
    }

    pub fn recording_pause(&self) -> Result<(), SkjaldError> {
        self.recording().pause().map_err(failed)
    }

    pub fn recording_resume(&self) -> Result<(), SkjaldError> {
        self.recording().resume().map_err(failed)
    }

    pub fn recording_state(&self) -> RecordingStateRecord {
        self.recording().state().into()
    }

    pub fn recording_persistence_state(&self) -> PersistenceState {
        self.recording().persistence_state().into()
    }

    /// Consent given: writes what was held, oldest first. Returns the seconds flushed.
    pub fn recording_release_hold(&self) -> Result<f64, SkjaldError> {
        self.recording().release_hold().map_err(failed)
    }

    /// The take is thrown away ("Not now"). Does not stop the recording; call `recording_stop`
    /// afterwards, which deletes the folder and saves nothing.
    pub fn recording_discard(&self) {
        self.recording().discard();
        // The invite's names belong to this take, and it is gone.
        crate::speech::set_attendees(Vec::new());
    }

    pub fn recording_set_consent_record(&self, record: ConsentRecordInput) {
        self.recording().set_consent_record(CoreConsent {
            announced_at: record.announced_at,
            region: record.region,
            language: record.language,
            wording: record.wording,
            strict: record.strict,
            participants: record
                .participants
                .into_iter()
                .map(|p| CoreParticipant { name: p.name, agreed: p.agreed })
                .collect(),
        });
    }

    /// A marker at `t` seconds into the recording, kept at once (not while held for consent).
    pub fn recording_add_marker(&self, t: f64) {
        self.recording().add_marker(t);
    }

    /// A typed note at `t` seconds into the recording.
    pub fn recording_add_note(&self, t: f64, text: String) {
        self.recording().add_note(t, &text);
    }

    /// Capture stopped for `duration` seconds at `t`: a call held the microphone.
    pub fn recording_add_gap(&self, t: f64, duration: f64) {
        self.recording().add_gap(t, duration, "call");
    }

    /// The calendar event this take is for (id, "apple" | "google" | "microsoft", the other attendees).
    pub fn recording_set_calendar_event(&self, id: String, source: String, attendees: Vec<String>) {
        let link = CalendarEventLink::parse(&id, &source).map(|l| l.with_attendees(&attendees));
        crate::speech::set_attendees(link.as_ref().map(|l| l.attendees.clone()).unwrap_or_default());
        self.recording().set_calendar_event(link);
    }

    /// "Language of this meeting": "auto" | "da" | "en" | "de". Applies to the chunks that follow.
    pub fn recording_set_language(&self, language: Option<String>) -> Result<(), SkjaldError> {
        self.recording().set_language(language).map_err(failed)
    }

    /// Free space where recordings are kept, for the "Storage almost full" notice.
    pub fn recording_storage_status(&self) -> StorageStatus {
        StorageStatus { free_bytes: skjald_core::recording::health::free_bytes_at(&self.recording().storage_dir()) }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Ends the take: drains the transcriber, finishes the file and saves the session.
    pub async fn recording_stop(&self) -> Result<StopResult, SkjaldError> {
        let out = self.recording().stop().await;
        crate::speech::set_attendees(Vec::new());
        let out = out.map_err(failed)?;
        Ok(StopResult {
            meeting_id: out.meeting_id,
            discarded: out.discarded,
            folder_path: out.folder_path,
            duration: out.duration,
        })
    }

    /// Takes on disk that never reached Stop, oldest first (the one being recorded is not listed).
    pub async fn recording_recoverable_takes(&self) -> Vec<RecoverableTakeRecord> {
        self.recording()
            .recoverable_takes()
            .await
            .into_iter()
            .map(|t| RecoverableTakeRecord {
                id: t.id,
                title: t.title,
                started_at: t.started_at,
                saved_seconds: t.saved_seconds,
                markers: t.markers as u64,
                notes: t.notes as u64,
            })
            .collect()
    }

    /// Makes a session of an unfinished take: the audio is repaired, the markers, notes, consent
    /// record and calendar link come back. The session has no transcript yet (it reads as
    /// unfinished); transcribe it with `retranscribe`, then `write_outcome`. Returns its id.
    pub async fn recording_recover_take(&self, id: String) -> Result<String, SkjaldError> {
        self.recording().recover_take(&id).await.map_err(failed)
    }

    /// Deletes an unfinished take for good.
    pub fn recording_discard_take(&self, id: String) -> Result<(), SkjaldError> {
        self.recording().discard_take(&id).map_err(failed)
    }

    /// Folders of saved takes that still hold their WAV, to be compacted. Call once at launch,
    /// before encoding anything.
    pub async fn recording_uncompacted_folders(&self) -> Vec<String> {
        self.recording().uncompacted_folders().await.into_iter().map(|p| p.to_string_lossy().to_string()).collect()
    }

    /// The host has written `audio-compacting.m4a` (AAC) in `folder`. The core decodes it, compares
    /// it with the WAV (length, and that it is not silence), and only then makes it `audio.m4a` and
    /// removes the WAV. A copy that does not match is deleted and the WAV is left as it was.
    pub async fn recording_finish_compaction(&self, folder: String) -> Result<CompactedRecord, SkjaldError> {
        let folder = std::path::PathBuf::from(folder);
        let encoded = folder.join(skjald_core::recording::compact::COMPACTING_FILE);
        tokio::task::spawn_blocking(move || skjald_core::recording::compact::finish_compaction(&folder, &encoded))
            .await
            .map_err(|e| failed(e.to_string()))?
            .map(|c| CompactedRecord {
                path: c.path.to_string_lossy().to_string(),
                wav_bytes: c.wav_bytes,
                m4a_bytes: c.m4a_bytes,
                seconds: c.seconds,
            })
            .map_err(failed)
    }
    // consent_settings / set_consent_region / announce_before_recording / set_announce_before_recording
    // are exported by settings.rs (Settings owns "where you record").
}
