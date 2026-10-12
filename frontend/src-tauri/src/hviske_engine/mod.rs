//! Danish speech recognition with syv.ai's hviske-v5-tiny, on ONNX Runtime.
//!
//! hviske is a Cohere-Transcribe fine-tune (Conformer encoder, 4-layer transformer decoder)
//! that whisper.cpp cannot run. Its authors publish an ONNX export (an fp32 encoder that also
//! produces the cross-attention K/V, and an int8 decoder step with an explicit KV cache), so
//! it runs on the same `ort` the Parakeet engine uses. The port of their reference
//! `hviske_onnx/runtime.py` (log-mel frontend, one encoder pass, then a greedy decoder loop) is
//! `skjald_core::engines::hviske`.
//!
//! Limits inherited from the model: Danish only, greedy decoding, clips over ~35 s degrade
//! (so longer audio is cut into 30 s windows here). The weights are CC BY-NC 4.0; see the
//! project notes before shipping them in a commercial build.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// The model itself (log-mel frontend, tokenizer, encoder pass and greedy decoder loop) and the files it needs live in
// skjald-core, shared with the native iPhone app. This file keeps what is the desktop app's: the shared engine with its
// load lock and idle unload, the trace file, the status command and the batch helper.
pub use skjald_core::engines::hviske::{missing_files, model_dir, HviskeModel, DEFAULT_HVISKE_MODEL, REQUIRED_FILES};

const SAMPLE_RATE: usize = 16_000;

static TRACE_FILE: OnceLock<PathBuf> = OnceLock::new();

/// Appends a timestamped line to `<app data>/models/hviske/trace.log` (and the normal log). iOS
/// gives no easy way to read the app's log, so this file can be pulled from the container.
/// Timings and sizes only: this file sits outside the data the wipe and erasure tools cover, so
/// it must never hold what was said.
pub fn trace<R: tauri::Runtime>(app: &tauri::AppHandle<R>, message: &str) {
    use std::io::Write;
    log::info!("hviske: {message}");
    let Some(dir) = models_dir(app) else { return };
    let path = TRACE_FILE.get_or_init(|| {
        let path = dir.join("hviske").join("trace.log");
        // Earlier builds wrote the transcribed text into this file; never keep it.
        let _ = std::fs::remove_file(&path);
        path
    });
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), message);
    }
}

/// Same, for code that has no app handle (the engine itself): only works once `trace` has run.
pub fn trace_plain(message: &str) {
    use std::io::Write;
    log::info!("hviske: {message}");
    if let Some(path) = TRACE_FILE.get() {
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{} {}", chrono::Local::now().format("%H:%M:%S%.3f"), message);
        }
    }
}

// ---------------------------------------------------------------------------
// Settings status
// ---------------------------------------------------------------------------

fn models_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<PathBuf> {
    use tauri::Manager;
    app.path().app_data_dir().ok().map(|d| d.join("models"))
}

#[derive(serde::Serialize)]
pub struct HviskeStatus {
    pub installed: bool,
    pub missing: Vec<String>,
}

#[tauri::command]
pub async fn hviske_status<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> Result<HviskeStatus, String> {
    let dir = models_dir(&app).ok_or("No app data directory")?;
    let missing: Vec<String> = missing_files(&model_dir(&dir, DEFAULT_HVISKE_MODEL)).iter().map(|f| f.to_string()).collect();
    Ok(HviskeStatus { installed: missing.is_empty(), missing })
}

// ---------------------------------------------------------------------------
// Shared engine
// ---------------------------------------------------------------------------

/// The loaded engine for a batch job (import, re-transcribe, transcribe the rest). `model` is the
/// name the caller was given; anything that is not a hviske model (a Whisper name from the screen)
/// means the default.
pub async fn engine_for_batch<R: tauri::Runtime>(app: &tauri::AppHandle<R>, model: Option<&str>) -> Result<Arc<HviskeEngine>> {
    let dir = models_dir(app).ok_or_else(|| anyhow!("No app data directory"))?;
    let name = model.filter(|m| m.starts_with("hviske")).unwrap_or(DEFAULT_HVISKE_MODEL).to_string();
    let engine = HviskeEngine::shared();
    let loading = engine.clone();
    tokio::task::spawn_blocking(move || loading.ensure_loaded(&dir, &name))
        .await
        .map_err(|e| anyhow!("hviske load task failed: {e}"))??;
    Ok(engine)
}

/// The app-wide hviske engine: one loaded model, used from the transcription worker.
pub struct HviskeEngine {
    model: Arc<Mutex<Option<HviskeModel>>>,
    name: Mutex<Option<String>>,
    /// Held while a model loads, so a recording and a batch job asking at once load it once
    /// (two copies are ~1.4 GB, more than a 4 GB iPhone allows).
    load_lock: Mutex<()>,
    /// Bumped on every use; an idle-unload task gives up when it is no longer the latest.
    uses: AtomicU64,
}

/// How long the model stays in memory after its last use. It holds ~700 MB, and loading takes a few seconds.
const IDLE_UNLOAD: std::time::Duration = std::time::Duration::from_secs(120);

static ENGINE: OnceLock<Arc<HviskeEngine>> = OnceLock::new();

impl HviskeEngine {
    pub fn shared() -> Arc<HviskeEngine> {
        ENGINE
            .get_or_init(|| Arc::new(HviskeEngine { model: Arc::new(Mutex::new(None)), name: Mutex::new(None), load_lock: Mutex::new(()), uses: AtomicU64::new(0) }))
            .clone()
    }

    pub fn is_model_loaded(&self) -> bool {
        self.model.lock().unwrap_or_else(|p| p.into_inner()).is_some()
    }

    pub fn current_model(&self) -> Option<String> {
        self.name.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Loads `name` from `<models_dir>/hviske/<name>` unless it is already loaded.
    pub fn ensure_loaded(&self, models_dir: &Path, name: &str) -> Result<()> {
        self.touch();
        let _loading = self.load_lock.lock().unwrap_or_else(|p| p.into_inner());
        if self.is_model_loaded() && self.current_model().as_deref() == Some(name) {
            return Ok(());
        }
        let dir = model_dir(models_dir, name);
        let started = std::time::Instant::now();
        trace_plain(&format!("loading {} from {}", name, dir.display()));
        let model = HviskeModel::load(&dir).map_err(|e| {
            trace_plain(&format!("load failed: {e:#}"));
            e
        })?;
        trace_plain(&format!("loaded {} in {:.1}s", name, started.elapsed().as_secs_f32()));
        *self.model.lock().unwrap_or_else(|p| p.into_inner()) = Some(model);
        *self.name.lock().unwrap_or_else(|p| p.into_inner()) = Some(name.to_string());
        Ok(())
    }

    /// Frees the model's memory. The next use loads it again.
    pub fn unload(&self) {
        let had = self.model.lock().unwrap_or_else(|p| p.into_inner()).take().is_some();
        *self.name.lock().unwrap_or_else(|p| p.into_inner()) = None;
        if had {
            trace_plain("unloaded");
        }
    }

    /// Marks the engine as used and (re)arms the idle unload: after `IDLE_UNLOAD` with no further
    /// use, and no recording running, the model is dropped. A recording that is quiet for longer
    /// keeps it, because the next chunk would otherwise find nothing loaded.
    fn touch(&self) {
        let mine = self.uses.fetch_add(1, Ordering::SeqCst) + 1;
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        let engine = Self::shared();
        handle.spawn(async move {
            loop {
                tokio::time::sleep(IDLE_UNLOAD).await;
                if engine.uses.load(Ordering::SeqCst) != mine {
                    return; // used again since: a newer task owns the timer
                }
                if crate::audio::recording_commands::is_recording().await {
                    continue;
                }
                // `unload` waits for a decode in progress: keep that off the async worker.
                let unloading = engine.clone();
                let _ = tokio::task::spawn_blocking(move || unloading.unload()).await;
                return;
            }
        });
    }

    /// Transcribes on a blocking thread so the async worker is not stalled.
    pub async fn transcribe(&self, audio: Vec<f32>, language: &str) -> Result<String> {
        self.touch();
        let model = self.model.clone();
        let language = language.to_string();
        tokio::task::spawn_blocking(move || {
            let mut guard = model.lock().unwrap_or_else(|p| p.into_inner());
            let model = guard.as_mut().ok_or_else(|| anyhow!("No hviske model loaded"))?;
            let started = std::time::Instant::now();
            let seconds = audio.len() as f32 / SAMPLE_RATE as f32;
            let result = model.transcribe(&audio, &language);
            match &result {
                Ok(text) => trace_plain(&format!("{:.1}s audio -> {:.2}s: {} chars", seconds, started.elapsed().as_secs_f32(), text.chars().count())),
                Err(e) => trace_plain(&format!("{:.1}s audio failed: {e:#}", seconds)),
            }
            result
        })
        .await
        .map_err(|e| anyhow!("hviske task failed: {e}"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// End-to-end decode against a downloaded model. Skipped unless SKJALD_HVISKE_MODEL_DIR
    /// points at the folder holding encoder.onnx, decoder.int8.onnx, ...
    ///
    ///   SKJALD_HVISKE_MODEL_DIR=<dir> SKJALD_HVISKE_WAV=<16 kHz mono wav> \
    ///   cargo test --release -p skjald --lib hviske_engine -- --nocapture
    #[test]
    fn transcribes_with_local_model() {
        let Ok(dir) = std::env::var("SKJALD_HVISKE_MODEL_DIR") else {
            eprintln!("SKIP: SKJALD_HVISKE_MODEL_DIR not set");
            return;
        };
        let Ok(wav) = std::env::var("SKJALD_HVISKE_WAV") else {
            eprintln!("SKIP: SKJALD_HVISKE_WAV not set");
            return;
        };
        let mut reader = hound::WavReader::open(&wav).expect("open wav");
        let spec = reader.spec();
        assert_eq!((spec.sample_rate, spec.channels), (16000, 1), "wav must be 16 kHz mono");
        let audio: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Int => reader.samples::<i16>().map(|s| s.expect("sample") as f32 / 32768.0).collect(),
            hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.expect("sample")).collect(),
        };

        let loaded = std::time::Instant::now();
        let mut model = HviskeModel::load(Path::new(&dir)).expect("load");
        eprintln!("load: {:.1}s", loaded.elapsed().as_secs_f32());
        for run in 0..2 {
            let started = std::time::Instant::now();
            let text = model.transcribe(&audio, "da").expect("transcribe");
            eprintln!(
                "run {run}: {:.2}s for {:.1}s audio\n{text}",
                started.elapsed().as_secs_f32(),
                audio.len() as f32 / SAMPLE_RATE as f32
            );
            assert!(!text.is_empty());
        }
    }
}
