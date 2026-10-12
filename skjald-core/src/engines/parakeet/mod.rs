//! Parakeet (NVIDIA NeMo, int8, ONNX Runtime) as a speech-to-text engine.
//!
//! The inference code is the Tauri app's (`parakeet_engine/model.rs`, now here and re-exported
//! there). [`ParakeetEngine`] wraps a loaded model and implements both seams the core defines for
//! an engine: [`crate::recording::Transcriber`] (live, one utterance at a time) and
//! [`crate::importing::ImportEngine`] (a whole file, cut into utterances). Which engine runs is
//! the host's choice from the saved model choice (`onboarding::config`); the model files are
//! downloaded by `onboarding::speech`.
//!
//! Parakeet v3 is multilingual and detects the language itself, so the meeting's language is not
//! used (the same as the Tauri app).

pub mod model;

pub use model::{softmax_probability, ParakeetError, ParakeetModel, TimestampedResult};

use crate::engines::audio16k;
use crate::engines::confidence::{summarize, ScoredToken};
use crate::importing::{ImportEngine, ProgressFn, TranscribeOutput, TranscribeRequest, TranscribedLine as ImportLine};
use crate::onboarding::speech::{is_model_available, PROVIDER_PARAKEET};
use crate::recording::segmenter::{Segmenter, SAMPLE_RATE};
use crate::recording::{TranscribedLine as LiveLine, Transcriber};
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// One utterance, as the engine returns it.
#[derive(Debug, Clone, PartialEq)]
pub struct ParakeetLine {
    pub text: String,
    pub confidence: Option<f32>,
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

/// A Parakeet model. Inference is serialised by a lock (one session per model). The model can be freed
/// ([`ParakeetEngine::unload`]) and is loaded again from its folder on the next use: it takes a large part of a phone's
/// memory, which the on-device outcome model needs.
pub struct ParakeetEngine {
    name: String,
    dir: PathBuf,
    model: Mutex<Option<ParakeetModel>>,
}

impl ParakeetEngine {
    /// Loads `<models_dir>/parakeet/<name>`. Blocking (a few seconds for the 670 MB model).
    pub fn load(models_dir: &Path, name: &str) -> Result<Arc<Self>> {
        if !is_model_available(models_dir, PROVIDER_PARAKEET, name) {
            return Err(anyhow!("The Parakeet model {name} is not downloaded"));
        }
        let dir = models_dir.join("parakeet").join(name);
        let model = Self::load_model(&dir, name)?;
        Ok(Arc::new(ParakeetEngine { name: name.to_string(), dir, model: Mutex::new(Some(model)) }))
    }

    /// Registers the model without loading it: the files are checked, and the model is loaded on first use (or by
    /// [`ParakeetEngine::ensure_loaded`]). The app does this at launch, so an idle app does not hold the model.
    pub fn lazy(models_dir: &Path, name: &str) -> Result<Arc<Self>> {
        if !is_model_available(models_dir, PROVIDER_PARAKEET, name) {
            return Err(anyhow!("The Parakeet model {name} is not downloaded"));
        }
        crate::diag::note("engine", &format!("parakeet {name} registered, not loaded"));
        Ok(Arc::new(ParakeetEngine { name: name.to_string(), dir: models_dir.join("parakeet").join(name), model: Mutex::new(None) }))
    }

    /// Loads the model now if it is not in memory.
    pub fn ensure_loaded(&self) -> Result<()> {
        let mut guard = self.model.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(Self::load_model(&self.dir, &self.name)?);
        }
        Ok(())
    }

    fn load_model(dir: &Path, name: &str) -> Result<ParakeetModel> {
        let started = std::time::Instant::now();
        // Every model in the catalogue is the int8 build; `ParakeetModel` falls back to fp32 files by name when the int8
        // ones are not there. Low memory: this engine is the phone's, and gives its memory back when unloaded.
        let model = ParakeetModel::new_low_memory(dir, true).map_err(|e| {
            crate::diag::note("engine", &format!("parakeet {name} failed to load: {e}"));
            anyhow!("Failed to load Parakeet model {name}: {e}")
        })?;
        crate::diag::note("engine", &format!("parakeet {name} loaded in {:.1} s", started.elapsed().as_secs_f32()));
        Ok(model)
    }

    pub fn model_name(&self) -> &str {
        &self.name
    }

    /// Whether the model is in memory.
    pub fn is_loaded(&self) -> bool {
        self.model.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Frees the model's memory (true when it was loaded). The engine stays usable: the next transcription loads the model
    /// again.
    pub fn unload(&self) -> bool {
        let freed = self.model.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
        if freed {
            crate::diag::note("engine", &format!("parakeet {} freed", self.name));
        }
        freed
    }

    /// Transcribes 16 kHz mono samples. `None` when the audio held no words.
    pub fn transcribe_samples(&self, samples: &[f32]) -> Result<Option<ParakeetLine>> {
        // The encoder cannot take much less than a second; pad short utterances with silence
        // rather than failing the line.
        const MIN_SAMPLES: usize = SAMPLE_RATE;
        let mut input = samples.to_vec();
        if input.len() < MIN_SAMPLES {
            input.resize(MIN_SAMPLES, 0.0);
        }
        let result = {
            let mut guard = self.model.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                *guard = Some(Self::load_model(&self.dir, &self.name)?);
            }
            let model = guard.as_mut().expect("loaded just above");
            model.transcribe_samples(input).map_err(|e| anyhow!("Parakeet transcription failed: {e}"))?
        };
        let text = result.text.trim().to_string();
        if text.is_empty() {
            return Ok(None);
        }
        let tokens: Vec<ScoredToken> =
            result.tokens.iter().zip(result.token_probs.iter()).map(|(p, &prob)| ScoredToken::new(p.clone(), prob)).collect();
        let confidence = summarize(&tokens, &text);
        Ok(Some(ParakeetLine {
            text,
            confidence: confidence.as_ref().map(|c| c.confidence),
            uncertain_word: confidence.as_ref().and_then(|c| c.uncertain.as_ref().map(|u| u.text.clone())),
            uncertain_start: confidence.as_ref().and_then(|c| c.uncertain.as_ref().map(|u| u.start as u32)),
            uncertain_end: confidence.as_ref().and_then(|c| c.uncertain.as_ref().map(|u| u.end as u32)),
        }))
    }
}

impl Transcriber for ParakeetEngine {
    fn transcribe(&self, samples: &[f32], _language: Option<&str>) -> Result<Vec<LiveLine>, String> {
        match self.transcribe_samples(samples).map_err(|e| e.to_string())? {
            None => Ok(Vec::new()),
            Some(l) => Ok(vec![LiveLine {
                text: l.text,
                confidence: l.confidence,
                uncertain_word: l.uncertain_word,
                uncertain_start: l.uncertain_start,
                uncertain_end: l.uncertain_end,
                language: None,
                engine: None,
            }]),
        }
    }
}

/// How much of an imported file is handed to the segmenter at a time.
const FEED_SECONDS: usize = 30;

impl crate::engines::routing::SpeechEngine for ParakeetEngine {
    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<LiveLine>, String> {
        Transcriber::transcribe(self, samples, language)
    }
    fn unload(&self) -> bool {
        ParakeetEngine::unload(self)
    }
    fn is_loaded(&self) -> bool {
        ParakeetEngine::is_loaded(self)
    }
    fn load(&self) -> Result<(), String> {
        self.ensure_loaded().map_err(|e| e.to_string())
    }
}

impl ImportEngine for ParakeetEngine {
    fn transcribe(&self, audio: &Path, _request: &TranscribeRequest, progress: ProgressFn<'_>) -> Result<TranscribeOutput> {
        if !progress("decoding", 15, "Decoding audio...") {
            return Err(anyhow!("Import cancelled"));
        }
        let samples = audio16k::decode_16k_mono(audio)?;
        let duration_seconds = samples.len() as f64 / SAMPLE_RATE as f64;

        if !progress("vad", 30, "Finding speech...") {
            return Err(anyhow!("Import cancelled"));
        }
        let mut segmenter = Segmenter::new();
        let mut utterances = Vec::new();
        for block in samples.chunks(FEED_SECONDS * SAMPLE_RATE) {
            utterances.extend(segmenter.feed(block));
        }
        utterances.extend(segmenter.finish());

        let mut lines: Vec<ImportLine> = Vec::new();
        let total = utterances.len().max(1);
        for (i, u) in utterances.iter().enumerate() {
            let pct = 35 + (45 * i / total) as u32;
            if !progress("transcribing", pct, &format!("Transcribing {} of {}...", i + 1, total)) {
                return Err(anyhow!("Import cancelled"));
            }
            // One bad utterance does not lose the whole file.
            match self.transcribe_samples(&u.samples) {
                Ok(Some(l)) => lines.push(ImportLine {
                    text: l.text,
                    start_ms: u.start * 1000.0,
                    end_ms: (u.start + u.duration()) * 1000.0,
                    confidence: l.confidence,
                    uncertain_word: l.uncertain_word,
                    uncertain_start: l.uncertain_start,
                    uncertain_end: l.uncertain_end,
                }),
                Ok(None) => {}
                Err(e) => log::warn!("Skipping an utterance Parakeet could not transcribe: {e}"),
            }
        }

        let warning = lines
            .is_empty()
            .then(|| ("No speech detected in audio file".to_string(), "The file was read, but no words were found in it.".to_string()));
        Ok(TranscribeOutput { lines, duration_seconds, warning })
    }
}
