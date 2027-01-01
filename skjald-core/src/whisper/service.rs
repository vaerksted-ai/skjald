//! The Whisper engine as the core's three speech seams: live transcription
//! ([`crate::recording::transcribe::Transcriber`]), audio import ([`crate::importing::ImportEngine`])
//! and the batch pieces "transcribe the rest" / "transcribe again" are built on (`rest.rs`).
//!
//! One [`WhisperService`] holds one model in memory and is shared by all three. Models are loaded
//! lazily on first use and found in `<app data>/models/ggml-<name>.bin`, where the onboarding
//! download puts them.

use super::audio::{self, SpeechSegment};
use super::engine::{ScoredText, WhisperEngine};
use crate::importing::{ImportEngine, ProgressFn, TranscribeOutput, TranscribeRequest, TranscribedLine as ImportLine};
use crate::onboarding::config::{DEFAULT_WHISPER_MODEL, WHISPER_MODEL_CATALOG};
use crate::onboarding::speech::{is_model_available, PROVIDER_WHISPER};
use crate::recording::transcribe::{TranscribedLine, Transcriber};
use anyhow::{anyhow, Result};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Segments shorter than this are clicks and breaths (100 ms).
const MIN_SEGMENT_SAMPLES: usize = 1_600;
/// The model stays loaded this long after the last live utterance when a batch job ends.
const LIVE_KEEP_ALIVE: Duration = Duration::from_secs(60);

/// What a batch transcription produced for one segment.
#[derive(Debug, Clone)]
pub struct TranscribedSegment {
    pub text: String,
    pub start_ms: f64,
    pub end_ms: f64,
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

pub struct WhisperService {
    engine: WhisperEngine,
    models_dir: PathBuf,
    /// The model chosen in settings (`large-v3-turbo`, `small-q5_1`, ...), used when a call names none.
    default_model: Mutex<Option<String>>,
    last_live: Mutex<Option<Instant>>,
    cancel: Arc<AtomicBool>,
    /// What Whisper is told to expect: the saved words, and the names in the meeting being read.
    words: Mutex<PromptWords>,
}

#[derive(Default)]
struct PromptWords {
    terms: Vec<crate::dictionary::SavedWord>,
    attendees: Vec<String>,
    /// The title and description of the calendar event, when known: saved words in it come first.
    event_text: String,
}

impl WhisperService {
    pub fn new(models_dir: PathBuf, default_model: Option<String>) -> Arc<Self> {
        Arc::new(WhisperService {
            engine: WhisperEngine::new(),
            models_dir,
            default_model: Mutex::new(default_model),
            last_live: Mutex::new(None),
            cancel: Arc::new(AtomicBool::new(false)),
            words: Mutex::new(PromptWords::default()),
        })
    }

    /// The saved word list (Settings > Language), most used first. Read by the next utterance.
    pub fn set_vocabulary(&self, terms: Vec<crate::dictionary::SavedWord>) {
        self.words.lock().unwrap_or_else(|e| e.into_inner()).terms = terms;
    }

    /// The names of the other people in the meeting being recorded or read; empty when there is no
    /// calendar event. Cleared when the take or job ends so one meeting's names never reach the next.
    pub fn set_attendees(&self, names: Vec<String>) {
        self.words.lock().unwrap_or_else(|e| e.into_inner()).attendees = names;
    }

    /// The calendar event's title and description for the meeting being read; empty clears it, like the names.
    pub fn set_event_text(&self, text: String) {
        self.words.lock().unwrap_or_else(|e| e.into_inner()).event_text = text;
    }

    /// The `initial_prompt` for Whisper, or `None` (the call is then made as it always was) when
    /// there are no saved words and no names.
    pub fn initial_prompt(&self) -> Option<String> {
        let words = self.words.lock().unwrap_or_else(|e| e.into_inner());
        crate::dictionary::compose_initial_prompt(&words.terms, &words.attendees, &words.event_text)
    }

    /// The `initial_prompt` with the saved words only: no names of people. For audio that belongs to no
    /// take running now (a file import), where the names kept for a recording would be someone else's.
    pub fn vocabulary_prompt(&self) -> Option<String> {
        let words = self.words.lock().unwrap_or_else(|e| e.into_inner());
        crate::dictionary::compose_initial_prompt(&words.terms, &[], "")
    }

    pub fn engine(&self) -> &WhisperEngine {
        &self.engine
    }

    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    pub fn set_default_model(&self, name: Option<String>) {
        *self.default_model.lock().unwrap_or_else(|e| e.into_inner()) = name;
    }

    /// The file for a model name, or for a path when `name` is one.
    pub fn model_file(&self, name: &str) -> PathBuf {
        let as_path = Path::new(name);
        if as_path.is_absolute() {
            return as_path.to_path_buf();
        }
        let file = WHISPER_MODEL_CATALOG
            .iter()
            .find(|(n, ..)| *n == name)
            .map(|(_, file, ..)| file.to_string())
            .unwrap_or_else(|| format!("ggml-{name}.bin"));
        self.models_dir.join(file)
    }

    /// Which downloaded model to use: the one asked for, else the one chosen in settings, else the
    /// first present of the catalog's own order starting at the default. Fails with a message the
    /// person can act on when no speech model is on the device.
    pub fn resolve_model(&self, requested: Option<&str>) -> Result<PathBuf> {
        let configured = self.default_model.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let named = requested.filter(|m| !m.is_empty()).map(str::to_string).or(configured);
        if let Some(name) = &named {
            let path = self.model_file(name);
            if self.usable(name, &path) {
                return Ok(path);
            }
        }
        let mut order: Vec<&str> = vec![DEFAULT_WHISPER_MODEL];
        order.extend(WHISPER_MODEL_CATALOG.iter().map(|(n, ..)| *n).filter(|n| *n != DEFAULT_WHISPER_MODEL));
        for name in order {
            let path = self.model_file(name);
            if self.usable(name, &path) {
                return Ok(path);
            }
        }
        Err(anyhow!(match named {
            Some(name) => format!("The speech model \"{name}\" {}", crate::onboarding::MODEL_NOT_ON_DEVICE),
            None => crate::onboarding::NO_MODEL_ON_DEVICE.to_string(),
        }))
    }

    /// A catalog model counts only when whole (a half-finished download is not loaded and crashes
    /// nothing); a path or an unlisted file counts when it exists.
    fn usable(&self, name: &str, path: &Path) -> bool {
        let in_catalog = WHISPER_MODEL_CATALOG.iter().any(|(n, ..)| *n == name);
        if in_catalog && path.parent() == Some(self.models_dir.as_path()) {
            is_model_available(&self.models_dir, PROVIDER_WHISPER, name)
        } else {
            path.is_file()
        }
    }

    pub fn ensure_loaded(&self, requested: Option<&str>) -> Result<()> {
        let path = self.resolve_model(requested)?;
        self.engine.load(&path)
    }

    /// Asks a running batch job to stop at its next utterance; the engine itself stops within a
    /// moment. Cleared by the next job.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }

    pub fn reset_cancel(&self) {
        self.cancel.store(false, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Transcribes cut speech segments one by one. `progress(index, total)` runs before each and
    /// returns `false` to stop (the result is then an error).
    pub fn transcribe_segments(
        &self,
        segments: &[SpeechSegment],
        language: Option<&str>,
        progress: impl FnMut(usize, usize, f64) -> bool,
    ) -> Result<Vec<TranscribedSegment>> {
        self.transcribe_segments_with_prompt(segments, language, self.initial_prompt(), progress)
    }

    /// [`Self::transcribe_segments`] with the hint chosen by the caller.
    pub fn transcribe_segments_with_prompt(
        &self,
        segments: &[SpeechSegment],
        language: Option<&str>,
        prompt: Option<String>,
        mut progress: impl FnMut(usize, usize, f64) -> bool,
    ) -> Result<Vec<TranscribedSegment>> {
        let total = segments.len();
        let mut out = Vec::new();
        for (i, segment) in segments.iter().enumerate() {
            if !progress(i, total, (segment.end_ms - segment.start_ms) / 1000.0) || self.is_cancelled() {
                return Err(anyhow!("Cancelled"));
            }
            if segment.samples.len() < MIN_SEGMENT_SAMPLES {
                continue;
            }
            let scored = self
                .engine
                .transcribe(&segment.samples, language, prompt.as_deref(), Some(&self.cancel))
                .map_err(|e| anyhow!("Transcription failed on segment {}: {}", i + 1, e))?;
            if self.is_cancelled() {
                return Err(anyhow!("Cancelled"));
            }
            let ScoredText { text, confidence, .. } = scored;
            if text.trim().is_empty() {
                continue;
            }
            let (confidence, word) = match confidence {
                Some(c) => (Some(c.confidence), c.uncertain),
                None => (None, None),
            };
            out.push(TranscribedSegment {
                text,
                start_ms: segment.start_ms,
                end_ms: segment.end_ms,
                confidence,
                uncertain_start: word.as_ref().map(|w| w.start as u32),
                uncertain_end: word.as_ref().map(|w| w.end as u32),
                uncertain_word: word.map(|w| w.text),
            });
        }
        Ok(out)
    }

    /// Decodes a file to 16 kHz mono and finds its speech, reporting `(stage, percent, message)`
    /// over the same 15..30 % the Tauri import uses. `report` returns `false` when cancelled.
    pub fn prepare_file(
        &self,
        path: &Path,
        report: &dyn Fn(&str, u32, &str) -> bool,
    ) -> Result<(Vec<SpeechSegment>, f64, usize)> {
        report("decoding", 15, "Decoding audio file...");
        let decode_report = |pct: u32, msg: &str| {
            report("decoding", 15 + pct * 5 / 100, msg);
        };
        let decoded = audio::decode_file(path, Some(&decode_report))?;
        let duration = decoded.duration_seconds;
        if !report("resampling", 20, "Converting audio format...") {
            return Err(anyhow!("Cancelled"));
        }
        let resample_report = |pct: u32, msg: &str| {
            report("resampling", 20 + pct * 5 / 100, msg);
        };
        let samples = decoded.to_whisper_format(Some(&resample_report))?;
        drop(decoded);
        let total_samples = samples.len();
        if !report("vad", 25, "Detecting speech segments...") {
            return Err(anyhow!("Cancelled"));
        }
        let segments = audio::speech_segments(&samples, |pct, found| {
            report("vad", 25 + pct * 5 / 100, &format!("Detecting speech segments... {pct}% ({found} found)"))
        })?;
        Ok((segments, duration, total_samples))
    }

    fn note_live(&self) {
        *self.last_live.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    fn live_recently(&self) -> bool {
        self.last_live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|t| t.elapsed() < LIVE_KEEP_ALIVE)
    }
}

impl Transcriber for WhisperService {
    fn merges_queued_speech(&self) -> bool {
        true
    }

    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
        self.note_live();
        self.ensure_loaded(None).map_err(|e| e.to_string())?;
        let scored = self
            .engine
            .transcribe(samples, language, self.initial_prompt().as_deref(), None)
            .map_err(|e| e.to_string())?;
        if scored.text.trim().is_empty() {
            return Ok(Vec::new());
        }
        let (confidence, word) = match scored.confidence {
            Some(c) => (Some(c.confidence), c.uncertain),
            None => (None, None),
        };
        Ok(vec![TranscribedLine {
            text: scored.text,
            confidence,
            uncertain_start: word.as_ref().map(|w| w.start as u32),
            uncertain_end: word.as_ref().map(|w| w.end as u32),
            uncertain_word: word.map(|w| w.text),
            language: scored.language,
            engine: None,
        }])
    }
}

impl crate::engines::routing::SpeechEngine for WhisperService {
    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String> {
        Transcriber::transcribe(self, samples, language)
    }
    fn unload(&self) -> bool {
        self.engine.unload()
    }
    fn is_loaded(&self) -> bool {
        self.engine.is_loaded()
    }
    fn load(&self) -> Result<(), String> {
        self.ensure_loaded(None).map_err(|e| e.to_string())
    }
}

impl ImportEngine for WhisperService {
    fn transcribe(
        &self,
        audio_path: &Path,
        request: &TranscribeRequest,
        progress: ProgressFn<'_>,
    ) -> Result<TranscribeOutput> {
        self.reset_cancel();
        let cancel_flag = self.cancel.clone();
        let report = |stage: &str, pct: u32, msg: &str| {
            let keep_going = progress(stage, pct, msg);
            if !keep_going {
                cancel_flag.store(true, Ordering::SeqCst);
            }
            keep_going
        };
        let (segments, duration, _) = self.prepare_file(audio_path, &report)?;
        if segments.is_empty() {
            // Nothing to write down: refuse, so no empty session is created.
            return Err(anyhow!(
                "No speech was found in this file. Check that it is the right recording and that it is not silent."
            ));
        }
        report("transcribing", 30, "Loading transcription engine...");
        self.ensure_loaded(request.model.as_deref())?;
        // An import is not the take being recorded: only the saved words go in the hint, never the names
        // of that take's invite.
        let lines = self.transcribe_segments_with_prompt(
            &segments,
            request.language.as_deref(),
            self.vocabulary_prompt(),
            |i, total, secs| {
                let pct = 30 + (i as f32 / total.max(1) as f32 * 50.0) as u32;
                report(
                    "transcribing",
                    pct,
                    &format!("Transcribing segment {} of {} ({:.1}s)...", i + 1, total, secs),
                )
            },
        )?;
        Ok(TranscribeOutput {
            lines: lines
                .into_iter()
                .map(|l| ImportLine {
                    text: l.text,
                    start_ms: l.start_ms,
                    end_ms: l.end_ms,
                    confidence: l.confidence,
                    uncertain_word: l.uncertain_word,
                    uncertain_start: l.uncertain_start,
                    uncertain_end: l.uncertain_end,
                })
                .collect(),
            duration_seconds: duration,
            warning: None,
        })
    }

    fn after_batch<'a>(&'a self, _request: &'a TranscribeRequest) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move { self.release_after_batch() })
    }
}

impl WhisperService {
    /// A phone cannot keep a 500 MB model and the outcome model both resident, so a batch job lets
    /// go of Whisper when it is done, unless a recording is using it.
    pub fn release_after_batch(&self) {
        if !self.live_recently() {
            self.engine.unload();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dictionary::SavedWord;

    /// A file of `mb` megabytes without writing them.
    fn sparse(dir: &Path, file: &str, mb: u64) {
        let f = std::fs::File::create(dir.join(file)).unwrap();
        f.set_len(mb * 1024 * 1024).unwrap();
    }

    #[test]
    fn no_model_gives_a_message_the_person_can_act_on() {
        let dir = tempfile::tempdir().unwrap();
        let service = WhisperService::new(dir.path().to_path_buf(), None);
        let message = service.resolve_model(None).unwrap_err().to_string();
        assert!(message.contains("Download one in Settings"), "{message}");
        let named = WhisperService::new(dir.path().to_path_buf(), Some("small".into()));
        assert!(named.resolve_model(None).unwrap_err().to_string().contains("\"small\""));
    }

    #[test]
    fn a_half_finished_download_is_not_a_model() {
        let dir = tempfile::tempdir().unwrap();
        sparse(dir.path(), "ggml-base-q5_1.bin", 10); // catalog says 57 MB
        let service = WhisperService::new(dir.path().to_path_buf(), Some("base-q5_1".into()));
        assert!(service.resolve_model(None).is_err());
    }

    #[test]
    fn the_chosen_model_wins_then_any_whole_one_is_used() {
        let dir = tempfile::tempdir().unwrap();
        sparse(dir.path(), "ggml-base-q5_1.bin", 57);
        sparse(dir.path(), "ggml-tiny-q5_1.bin", 31);
        let chosen = WhisperService::new(dir.path().to_path_buf(), Some("tiny-q5_1".into()));
        assert!(chosen.resolve_model(None).unwrap().ends_with("ggml-tiny-q5_1.bin"));
        // A call that names a model overrides the setting.
        assert!(chosen.resolve_model(Some("base-q5_1")).unwrap().ends_with("ggml-base-q5_1.bin"));
        // The chosen one is not on the device: use what is.
        let other = WhisperService::new(dir.path().to_path_buf(), Some("large-v3".into()));
        assert!(other.resolve_model(None).unwrap().to_string_lossy().contains("q5_1"));
    }

    #[test]
    fn the_prompt_is_the_names_then_the_saved_words_and_empty_when_there_are_none() {
        let dir = tempfile::tempdir().unwrap();
        let service = WhisperService::new(dir.path().to_path_buf(), None);
        // Nothing saved: no prompt, so the call is the one made before this existed.
        assert_eq!(service.initial_prompt(), None);
        service.set_vocabulary(vec![SavedWord::new("Hjørring", 0), SavedWord::new("Ørsted", 2)]);
        assert_eq!(service.initial_prompt().as_deref(), Some("Ørsted, Hjørring"));
        service.set_attendees(vec!["Mette Fog".into()]);
        assert_eq!(service.initial_prompt().as_deref(), Some("Mette Fog, Ørsted, Hjørring"));
        // A saved word in the event's text comes right after the names.
        service.set_event_text("Visit to Hjørring".into());
        assert_eq!(service.initial_prompt().as_deref(), Some("Mette Fog, Hjørring, Ørsted"));
        service.set_event_text(String::new());
        // The names go with the meeting; the saved words stay.
        service.set_attendees(Vec::new());
        assert_eq!(service.initial_prompt().as_deref(), Some("Ørsted, Hjørring"));
        service.set_vocabulary(Vec::new());
        assert_eq!(service.initial_prompt(), None);
    }

    #[test]
    fn an_import_hint_has_the_saved_words_and_never_the_names_of_a_take() {
        let dir = tempfile::tempdir().unwrap();
        let service = WhisperService::new(dir.path().to_path_buf(), None);
        service.set_vocabulary(vec![SavedWord::new("Hjørring", 0)]);
        service.set_attendees(vec!["Mette Fog".into()]);
        service.set_event_text("Hjørring and Ørsted".into());
        assert_eq!(service.vocabulary_prompt().as_deref(), Some("Hjørring"));
        service.set_vocabulary(Vec::new());
        assert_eq!(service.vocabulary_prompt(), None);
    }

    #[test]
    fn cancelling_is_cleared_by_the_next_job() {
        let dir = tempfile::tempdir().unwrap();
        let service = WhisperService::new(dir.path().to_path_buf(), None);
        service.cancel();
        assert!(service.is_cancelled());
        service.reset_cancel();
        assert!(!service.is_cancelled());
    }
}
