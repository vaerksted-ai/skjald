//! Danish speech recognition with syv.ai's hviske-v5-tiny, on ONNX Runtime.
//!
//! hviske is a Cohere-Transcribe fine-tune (Conformer encoder, 4-layer transformer decoder) that
//! whisper.cpp cannot run. Its authors publish an ONNX export (an fp32 encoder that also produces the
//! cross-attention K/V, and an int8 decoder step with an explicit KV cache), so it runs on the same
//! `ort` the Parakeet engine uses. The inference is in [`model`]; [`HviskeEngine`] wraps a loaded model
//! and implements both seams the core defines for an engine, like [`crate::engines::parakeet`]:
//! [`crate::recording::Transcriber`] (live, one utterance at a time) and
//! [`crate::importing::ImportEngine`] (a whole file, cut into utterances).
//!
//! **Licence.** The weights are CC BY-NC 4.0 and the repository is gated on Hugging Face, cleared by syv.ai for
//! the design partners only. They are never in the repository or on a public address. A partner build carries them
//! inside the app (`link_bundled`, `docs/BUNDLED_HVISKE.md`) and goes only to a TestFlight group of design partners; a public
//! release, or a build for any other group, must not.
//!
//! The file layout ([`REQUIRED_FILES`], [`missing_files`], [`status`]) is always built, so a host can
//! say whether the model is on the device in a build without ONNX Runtime; the engine is behind the
//! `hviske` cargo feature.

use std::path::{Path, PathBuf};

pub mod download;

#[cfg(feature = "hviske")]
mod model;

/// The inference itself, for a host that wants the model without [`HviskeEngine`] (the desktop app keeps its own load
/// lock and idle unload around it).
#[cfg(feature = "hviske")]
pub use model::HviskeModel;

#[cfg(feature = "hviske")]
pub use engine::HviskeEngine;

/// The folder name under `<models dir>/hviske/` and the id stored in the transcript settings.
pub const DEFAULT_HVISKE_MODEL: &str = "hviske-v5-tiny";

/// The provider name stored in `transcript_settings` for this engine.
pub const PROVIDER_HVISKE: &str = "hviske";

/// Files that must be present in the model folder.
pub const REQUIRED_FILES: &[&str] = &[
    "encoder.onnx",
    "encoder.onnx.data",
    "decoder.int8.onnx",
    "mel_filters.npy",
    "tokenizer.json",
    "config.json",
    "generation_config.json",
];

/// `<models dir>/hviske/<model>`.
pub fn model_dir(models_dir: &Path, model: &str) -> PathBuf {
    models_dir.join("hviske").join(model)
}

/// The required files missing from `dir` (empty when the model is complete).
pub fn missing_files(dir: &Path) -> Vec<&'static str> {
    REQUIRED_FILES.iter().copied().filter(|f| !dir.join(f).is_file()).collect()
}

/// Whether the model is on the device, and what is missing when it is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HviskeStatus {
    pub installed: bool,
    pub missing: Vec<String>,
}

pub fn status(models_dir: &Path, model: &str) -> HviskeStatus {
    let missing: Vec<String> = missing_files(&model_dir(models_dir, model)).iter().map(|f| f.to_string()).collect();
    HviskeStatus { installed: missing.is_empty(), missing }
}

/// Makes the model that ships inside the app (a partner build, see `docs/BUNDLED_HVISKE.md`) the model on the device,
/// without copying it: `<models dir>/hviske/<model>` becomes a link to `source`, the folder in the app bundle. A copy
/// would cost the phone another 740 MB. The bundle's path changes with every install of the app, so the link is made
/// again when it points somewhere else. A real folder already there (copied by hand, or downloaded) is left alone.
/// Returns whether the link was made or changed.
#[cfg(unix)]
pub fn link_bundled(source: &Path, models_dir: &Path, model: &str) -> anyhow::Result<bool> {
    let missing = missing_files(source);
    if !missing.is_empty() {
        anyhow::bail!("The bundled hviske model is incomplete (missing: {})", missing.join(", "));
    }
    let target = model_dir(models_dir, model);
    if let Ok(meta) = std::fs::symlink_metadata(&target) {
        if !meta.file_type().is_symlink() {
            return Ok(false); // a real folder: someone put it there
        }
        if std::fs::read_link(&target).map(|p| p == source).unwrap_or(false) {
            return Ok(false);
        }
        std::fs::remove_file(&target)?;
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(source, &target)?;
    Ok(true)
}

#[cfg(not(unix))]
pub fn link_bundled(_source: &Path, _models_dir: &Path, _model: &str) -> anyhow::Result<bool> {
    Ok(false)
}

#[cfg(all(test, unix))]
mod bundled_tests {
    use super::*;

    fn fake_model(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
        for f in REQUIRED_FILES {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
    }

    #[test]
    fn the_bundled_model_is_linked_and_counts_as_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = tmp.path().join("bundle/hviske-v5-tiny");
        let models = tmp.path().join("models");
        fake_model(&bundle);
        assert!(link_bundled(&bundle, &models, DEFAULT_HVISKE_MODEL).unwrap());
        assert!(status(&models, DEFAULT_HVISKE_MODEL).installed);
        // Again: nothing to do.
        assert!(!link_bundled(&bundle, &models, DEFAULT_HVISKE_MODEL).unwrap());
    }

    #[test]
    fn a_new_bundle_path_after_an_update_replaces_the_link() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("old/hviske-v5-tiny"), tmp.path().join("new/hviske-v5-tiny"));
        let models = tmp.path().join("models");
        fake_model(&old);
        fake_model(&new);
        link_bundled(&old, &models, DEFAULT_HVISKE_MODEL).unwrap();
        assert!(link_bundled(&new, &models, DEFAULT_HVISKE_MODEL).unwrap());
        assert_eq!(std::fs::read_link(model_dir(&models, DEFAULT_HVISKE_MODEL)).unwrap(), new);
    }

    #[test]
    fn a_real_folder_is_left_alone_and_an_incomplete_bundle_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let bundle = tmp.path().join("bundle/hviske-v5-tiny");
        let models = tmp.path().join("models");
        fake_model(&bundle);
        fake_model(&model_dir(&models, DEFAULT_HVISKE_MODEL));
        assert!(!link_bundled(&bundle, &models, DEFAULT_HVISKE_MODEL).unwrap());
        assert!(!std::fs::symlink_metadata(model_dir(&models, DEFAULT_HVISKE_MODEL)).unwrap().file_type().is_symlink());

        let partial = tmp.path().join("partial/hviske-v5-tiny");
        std::fs::create_dir_all(&partial).unwrap();
        std::fs::write(partial.join("config.json"), b"x").unwrap();
        assert!(link_bundled(&partial, &tmp.path().join("other"), DEFAULT_HVISKE_MODEL).is_err());
    }
}

#[cfg(feature = "hviske")]
mod engine {
    use super::model::{HviskeModel, SAMPLE_RATE};
    use super::{model_dir, status};
    use crate::importing::{ImportEngine, ProgressFn, TranscribeOutput, TranscribeRequest, TranscribedLine as ImportLine};
    use crate::recording::segmenter::Segmenter;
    use crate::recording::{TranscribedLine as LiveLine, Transcriber};
    use anyhow::{anyhow, Result};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    /// The model only speaks Danish; a language hint cannot change that.
    const LANGUAGE: &str = "da";

    /// How much of an imported file is handed to the segmenter at a time.
    const FEED_SECONDS: usize = 30;

    /// A hviske model. Inference is serialised by a lock (one session per model). The model can be freed
    /// ([`HviskeEngine::unload`]) and is loaded again from its folder on the next use: it takes well over a gigabyte
    /// on a phone, which the on-device outcome model needs.
    pub struct HviskeEngine {
        name: String,
        dir: PathBuf,
        model: Mutex<Option<HviskeModel>>,
    }

    impl HviskeEngine {
        /// Loads `<models_dir>/hviske/<name>`. Blocking (a few seconds).
        pub fn load(models_dir: &Path, name: &str) -> Result<Arc<Self>> {
            let state = status(models_dir, name);
            if !state.installed {
                crate::diag::note("engine", &format!("hviske {name} is not on this device (missing: {})", state.missing.join(", ")));
                return Err(anyhow!("The hviske model {name} is not on this device (missing: {})", state.missing.join(", ")));
            }
            crate::engines::ensure_onnx_runtime_available()?;
            let dir = model_dir(models_dir, name);
            let model = Self::load_model(&dir, name)?;
            Ok(Arc::new(HviskeEngine { name: name.to_string(), dir, model: Mutex::new(Some(model)) }))
        }

        /// Registers the model without loading it: the files are checked, and the model is loaded on first use (or by
        /// [`HviskeEngine::ensure_loaded`]). The app does this at launch, so an idle app does not hold the model's 700 MB.
        pub fn lazy(models_dir: &Path, name: &str) -> Result<Arc<Self>> {
            let state = status(models_dir, name);
            if !state.installed {
                crate::diag::note("engine", &format!("hviske {name} is not on this device (missing: {})", state.missing.join(", ")));
                return Err(anyhow!("The hviske model {name} is not on this device (missing: {})", state.missing.join(", ")));
            }
            crate::diag::note("engine", &format!("hviske {name} registered, not loaded"));
            Ok(Arc::new(HviskeEngine { name: name.to_string(), dir: model_dir(models_dir, name), model: Mutex::new(None) }))
        }

        /// Loads the model now if it is not in memory (a few seconds on a phone).
        pub fn ensure_loaded(&self) -> Result<()> {
            let mut guard = self.model.lock().unwrap_or_else(|e| e.into_inner());
            if guard.is_none() {
                *guard = Some(Self::load_model(&self.dir, &self.name)?);
            }
            Ok(())
        }

        fn load_model(dir: &Path, name: &str) -> Result<HviskeModel> {
            let started = std::time::Instant::now();
            let model = HviskeModel::load_low_memory(dir).map_err(|e| {
                crate::diag::note("engine", &format!("hviske {name} failed to load: {e:#}"));
                anyhow!("Failed to load hviske model {name}: {e:#}")
            })?;
            log::info!("hviske: loaded {name} in {:.1}s", started.elapsed().as_secs_f32());
            crate::diag::note("engine", &format!("hviske {name} loaded in {:.1} s", started.elapsed().as_secs_f32()));
            Ok(model)
        }

        pub fn model_name(&self) -> &str {
            &self.name
        }

        /// Whether the model is in memory.
        pub fn is_loaded(&self) -> bool {
            self.model.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        }

        /// Frees the model's memory (true when it was loaded). The engine stays usable: the next transcription loads the
        /// model again.
        pub fn unload(&self) -> bool {
            let freed = self.model.lock().unwrap_or_else(|e| e.into_inner()).take().is_some();
            if freed {
                log::info!("hviske: freed {}", self.name);
                crate::diag::note("engine", &format!("hviske {} freed", self.name));
            }
            freed
        }

        /// Transcribes 16 kHz mono samples. `None` when the audio held no words.
        pub fn transcribe_samples(&self, samples: &[f32]) -> Result<Option<String>> {
            let started = std::time::Instant::now();
            let text = {
                let mut guard = self.model.lock().unwrap_or_else(|e| e.into_inner());
                if guard.is_none() {
                    *guard = Some(Self::load_model(&self.dir, &self.name)?);
                }
                let model = guard.as_mut().expect("loaded just above");
                model.transcribe(samples, LANGUAGE).map_err(|e| anyhow!("hviske transcription failed: {e:#}"))?
            };
            log::info!("hviske: {:.1}s of audio in {:.2}s", samples.len() as f32 / SAMPLE_RATE as f32, started.elapsed().as_secs_f32());
            let text = text.trim().to_string();
            Ok((!text.is_empty()).then_some(text))
        }
    }

    impl Transcriber for HviskeEngine {
        fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<LiveLine>, String> {
            if let Some(lang) = language.filter(|l| !matches!(*l, "auto" | "da")) {
                log::warn!("hviske only transcribes Danish; ignoring the language '{lang}'");
            }
            match self.transcribe_samples(samples).map_err(|e| e.to_string())? {
                None => Ok(Vec::new()),
                // The model gives no per-token scores, so there is no confidence to report.
                Some(text) => Ok(vec![LiveLine {
                    text,
                    confidence: None,
                    uncertain_word: None,
                    uncertain_start: None,
                    uncertain_end: None,
                    language: Some(LANGUAGE.to_string()),
                    engine: None,
                }]),
            }
        }
    }

    impl crate::engines::routing::SpeechEngine for HviskeEngine {
        fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<LiveLine>, String> {
            Transcriber::transcribe(self, samples, language)
        }
        fn unload(&self) -> bool {
            HviskeEngine::unload(self)
        }
        fn is_loaded(&self) -> bool {
            HviskeEngine::is_loaded(self)
        }
        fn load(&self) -> Result<(), String> {
            self.ensure_loaded().map_err(|e| e.to_string())
        }
    }

    impl crate::engines::routing::SegmentEngine for HviskeEngine {
        fn read_segments(
            &self,
            segments: &[crate::engines::routing::Segment],
            _language: Option<&str>,
            progress: &mut dyn FnMut(usize, usize, f64) -> bool,
        ) -> Result<Vec<crate::engines::routing::SegmentLine>, String> {
            let total = segments.len();
            let mut out = Vec::new();
            for (i, segment) in segments.iter().enumerate() {
                if !progress(i, total, (segment.end_ms - segment.start_ms) / 1000.0) {
                    return Err("Cancelled".to_string());
                }
                if segment.samples.len() < 1_600 {
                    continue;
                }
                match self.transcribe_samples(&segment.samples) {
                    Ok(Some(text)) => out.push(crate::engines::routing::SegmentLine {
                        text,
                        start_ms: segment.start_ms,
                        end_ms: segment.end_ms,
                        confidence: None,
                        uncertain_word: None,
                        uncertain_start: None,
                        uncertain_end: None,
                    }),
                    Ok(None) => {}
                    // One bad segment does not lose the file.
                    Err(e) => log::warn!("Skipping a segment hviske could not transcribe: {e}"),
                }
            }
            Ok(out)
        }
        fn unload(&self) -> bool {
            HviskeEngine::unload(self)
        }
    }

    impl ImportEngine for HviskeEngine {
        fn transcribe(&self, audio: &Path, _request: &TranscribeRequest, progress: ProgressFn<'_>) -> Result<TranscribeOutput> {
            if !progress("decoding", 15, "Decoding audio...") {
                return Err(anyhow!("Import cancelled"));
            }
            let samples = crate::engines::audio16k::decode_16k_mono(audio)?;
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
                    Ok(Some(text)) => lines.push(ImportLine {
                        text,
                        start_ms: u.start * 1000.0,
                        end_ms: (u.start + u.duration()) * 1000.0,
                        confidence: None,
                        uncertain_word: None,
                        uncertain_start: None,
                        uncertain_end: None,
                    }),
                    Ok(None) => {}
                    Err(e) => log::warn!("Skipping an utterance hviske could not transcribe: {e}"),
                }
            }

            let warning = lines
                .is_empty()
                .then(|| ("No speech detected in audio file".to_string(), "The file was read, but no words were found in it.".to_string()));
            Ok(TranscribeOutput { lines, duration_seconds, warning })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_lists_every_file() {
        let dir = tempfile::tempdir().unwrap();
        let state = status(dir.path(), DEFAULT_HVISKE_MODEL);
        assert!(!state.installed);
        assert_eq!(state.missing.len(), REQUIRED_FILES.len());
    }

    #[test]
    fn a_complete_folder_is_installed_and_a_partial_one_names_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let folder = model_dir(dir.path(), DEFAULT_HVISKE_MODEL);
        std::fs::create_dir_all(&folder).unwrap();
        for f in REQUIRED_FILES.iter().filter(|f| **f != "tokenizer.json") {
            std::fs::write(folder.join(f), b"x").unwrap();
        }
        let partial = status(dir.path(), DEFAULT_HVISKE_MODEL);
        assert!(!partial.installed);
        assert_eq!(partial.missing, vec!["tokenizer.json".to_string()]);
        std::fs::write(folder.join("tokenizer.json"), b"{}").unwrap();
        assert!(status(dir.path(), DEFAULT_HVISKE_MODEL).installed);
    }

    #[test]
    fn the_folder_is_under_hviske_in_the_models_directory() {
        assert_eq!(model_dir(Path::new("/m"), "x"), PathBuf::from("/m/hviske/x"));
    }
}
