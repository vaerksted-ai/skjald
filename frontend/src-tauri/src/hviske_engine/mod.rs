//! Danish speech recognition with syv.ai's hviske-v5-tiny, on ONNX Runtime.
//!
//! hviske is a Cohere-Transcribe fine-tune (Conformer encoder, 4-layer transformer decoder)
//! that whisper.cpp cannot run. Its authors publish an ONNX export (an fp32 encoder that also
//! produces the cross-attention K/V, and an int8 decoder step with an explicit KV cache), so
//! it runs on the same `ort` the Parakeet engine uses. This file is a port of their reference
//! `hviske_onnx/runtime.py`: log-mel frontend, one encoder pass, then a greedy decoder loop.
//!
//! Limits inherited from the model: Danish only, greedy decoding, clips over ~35 s degrade
//! (so longer audio is cut into 30 s windows here). The weights are CC BY-NC 4.0; see the
//! project notes before shipping them in a commercial build.

use anyhow::{anyhow, bail, Context, Result};
use ndarray::{Array2, ArrayD, IxDyn};
use ort::inputs;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;
use realfft::RealFftPlanner;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// Folder name under `<app data>/models/hviske/` and the id stored in the transcript config.
pub const DEFAULT_HVISKE_MODEL: &str = "hviske-v5-tiny";

const SAMPLE_RATE: usize = 16_000;
const N_FFT: usize = 512;
const WIN_LENGTH: usize = 400;
const HOP_LENGTH: usize = 160;
const PREEMPH: f32 = 0.97;
const LOG_GUARD: f32 = 5.960_464_5e-8; // 2^-24
const STD_EPS: f32 = 1e-5;
/// The model's training clips are at most 35 s; stay a little under.
const MAX_WINDOW_SAMPLES: usize = 30 * SAMPLE_RATE;
/// Below this there is not even one usable frame pair.
const MIN_SAMPLES: usize = 2 * HOP_LENGTH;
const MAX_NEW_TOKENS: usize = 448;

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

/// `<models dir>/hviske/<model>`.
pub fn model_dir(models_dir: &Path, model: &str) -> PathBuf {
    models_dir.join("hviske").join(model)
}

/// The required files missing from `dir` (empty when the model is complete).
pub fn missing_files(dir: &Path) -> Vec<&'static str> {
    REQUIRED_FILES.iter().copied().filter(|f| !dir.join(f).is_file()).collect()
}

// ---------------------------------------------------------------------------
// Frontend
// ---------------------------------------------------------------------------

/// Round f32 to bfloat16 precision (round to nearest even) and back. The reference feature
/// extractor stores its window as bfloat16.
fn bf16_round(x: f32) -> f32 {
    let u = x.to_bits();
    let rounding = ((u >> 16) & 1) + 0x7FFF;
    f32::from_bits(u.wrapping_add(rounding) & 0xFFFF_0000)
}

/// 400-sample Hann window (bf16-rounded) centred in a 512-sample frame.
fn padded_window() -> Vec<f32> {
    let mut win = vec![0.0f32; N_FFT];
    let left = (N_FFT - WIN_LENGTH) / 2;
    for n in 0..WIN_LENGTH {
        let v = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / (WIN_LENGTH - 1) as f32).cos();
        win[left + n] = bf16_round(v);
    }
    win
}

/// Reads a little-endian f32 2-D `.npy` file: (rows, cols, data).
fn read_npy_f32_2d(bytes: &[u8]) -> Result<(usize, usize, Vec<f32>)> {
    if bytes.len() < 12 || &bytes[..6] != b"\x93NUMPY" {
        bail!("not an .npy file");
    }
    let (header_len, start) = match bytes[6] {
        1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10),
        _ => (u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize, 12),
    };
    let header = std::str::from_utf8(bytes.get(start..start + header_len).context("short .npy header")?)?;
    if !header.contains("<f4") || header.contains("'fortran_order': True") {
        bail!("unsupported .npy layout: {header}");
    }
    let shape_at = header.find("'shape':").context("no shape in .npy header")?;
    let open = header[shape_at..].find('(').context("bad shape")? + shape_at;
    let close = header[open..].find(')').context("bad shape")? + open;
    let dims: Vec<usize> = header[open + 1..close]
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if dims.len() != 2 {
        bail!("expected a 2-D array, got {dims:?}");
    }
    let body = &bytes[start + header_len..];
    if body.len() != dims[0] * dims[1] * 4 {
        bail!("mel filter data has {} bytes, expected {}", body.len(), dims[0] * dims[1] * 4);
    }
    let data = body.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    Ok((dims[0], dims[1], data))
}

struct Frontend {
    /// [n_mels, n_fft/2 + 1], row-major.
    mel_filters: Vec<f32>,
    n_mels: usize,
    window: Vec<f32>,
}

impl Frontend {
    /// Log-mel features, `[n_mels * n_frames]` laid out mel-major, plus the count of valid frames.
    fn features(&self, audio: &[f32]) -> (Vec<f32>, usize, usize) {
        let n = audio.len();
        let valid = n / HOP_LENGTH;
        let n_frames = valid + 1;
        let bins = N_FFT / 2 + 1;

        // Pre-emphasis, then zero padding of n_fft/2 on both sides.
        let mut x = vec![0.0f32; n + N_FFT];
        x[N_FFT / 2] = audio[0];
        for i in 1..n {
            x[N_FFT / 2 + i] = audio[i] - PREEMPH * audio[i - 1];
        }

        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(N_FFT);
        let mut input = fft.make_input_vec();
        let mut spectrum = fft.make_output_vec();
        let mut scratch = fft.make_scratch_vec();
        let mut power = vec![0.0f32; bins];

        let mut mel = vec![0.0f32; self.n_mels * n_frames];
        for t in 0..n_frames {
            let base = t * HOP_LENGTH;
            for k in 0..N_FFT {
                input[k] = x[base + k] * self.window[k];
            }
            fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch)
                .expect("fft size is fixed");
            for k in 0..bins {
                power[k] = spectrum[k].norm_sqr();
            }
            for m in 0..self.n_mels {
                let row = &self.mel_filters[m * bins..(m + 1) * bins];
                let mut acc = 0.0f32;
                for k in 0..bins {
                    acc += row[k] * power[k];
                }
                mel[m * n_frames + t] = (acc + LOG_GUARD).ln();
            }
        }

        // Per-feature normalisation over the valid frames (unbiased std), padding frames zeroed.
        for m in 0..self.n_mels {
            let row = &mut mel[m * n_frames..(m + 1) * n_frames];
            let mean = row[..valid].iter().sum::<f32>() / valid as f32;
            let var = row[..valid].iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / (valid - 1) as f32;
            let std = var.sqrt() + STD_EPS;
            for v in row[..valid].iter_mut() {
                *v = (*v - mean) / std;
            }
            for v in row[valid..].iter_mut() {
                *v = 0.0;
            }
        }
        (mel, n_frames, valid)
    }
}

// ---------------------------------------------------------------------------
// Tokenizer (BPE with byte fallback; only the vocabulary is needed)
// ---------------------------------------------------------------------------

struct Tokenizer {
    piece_to_id: HashMap<String, i64>,
    id_to_piece: Vec<String>,
}

impl Tokenizer {
    fn load(path: &Path) -> Result<Self> {
        #[derive(serde::Deserialize)]
        struct File {
            model: Model,
        }
        #[derive(serde::Deserialize)]
        struct Model {
            vocab: HashMap<String, i64>,
        }
        let file: File = serde_json::from_slice(&std::fs::read(path)?).context("parse tokenizer.json")?;
        let size = file.model.vocab.values().copied().max().unwrap_or(-1) + 1;
        let mut id_to_piece = vec![String::new(); size as usize];
        for (piece, id) in &file.model.vocab {
            id_to_piece[*id as usize] = piece.clone();
        }
        Ok(Self { piece_to_id: file.model.vocab, id_to_piece })
    }

    fn id(&self, piece: &str) -> Result<i64> {
        self.piece_to_id.get(piece).copied().ok_or_else(|| anyhow!("tokenizer has no piece {piece}"))
    }

    fn is_control(piece: &str) -> bool {
        piece.starts_with("<|") || matches!(piece, "<pad>" | "<unk>" | "<s>" | "</s>")
    }

    fn decode(&self, ids: &[i64]) -> String {
        let mut out = String::new();
        let mut bytes: Vec<u8> = Vec::new();
        let flush = |bytes: &mut Vec<u8>, out: &mut String| {
            if !bytes.is_empty() {
                out.push_str(&String::from_utf8_lossy(bytes));
                bytes.clear();
            }
        };
        for &id in ids {
            let Some(piece) = self.id_to_piece.get(id as usize) else { continue };
            if Self::is_control(piece) {
                continue;
            }
            // Byte-fallback pieces look like `<0xE2>`.
            if piece.len() == 6 && piece.starts_with("<0x") && piece.ends_with('>') {
                if let Ok(b) = u8::from_str_radix(&piece[3..5], 16) {
                    bytes.push(b);
                    continue;
                }
            }
            flush(&mut bytes, &mut out);
            out.push_str(&piece.replace('\u{2581}', " "));
        }
        flush(&mut bytes, &mut out);
        out.trim().to_string()
    }
}

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

/// A loaded hviske model. Inference needs `&mut` (ONNX sessions), so share it behind a lock.
pub struct HviskeModel {
    encoder: Session,
    decoder: Session,
    frontend: Frontend,
    tokenizer: Tokenizer,
    start_id: i64,
    eos_id: i64,
    n_layers: usize,
    heads: usize,
    head_dim: usize,
}

impl HviskeModel {
    pub fn load(dir: &Path) -> Result<Self> {
        let missing = missing_files(dir);
        if !missing.is_empty() {
            bail!("hviske model files missing in {}: {}", dir.display(), missing.join(", "));
        }

        let session = |file: &str| -> Result<Session> {
            Ok(Session::builder()?
                .with_optimization_level(GraphOptimizationLevel::Level3)?
                // The graphs are small: more threads lose to the overhead (per the model card).
                .with_intra_threads(2)?
                .commit_from_file(dir.join(file))?)
        };
        let encoder = session("encoder.onnx").context("load hviske encoder")?;
        let decoder = session("decoder.int8.onnx").context("load hviske decoder")?;

        let (n_mels, bins, mel_filters) = read_npy_f32_2d(&std::fs::read(dir.join("mel_filters.npy"))?)?;
        if bins != N_FFT / 2 + 1 {
            bail!("mel filters have {bins} bins, expected {}", N_FFT / 2 + 1);
        }

        let gen: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("generation_config.json"))?)?;
        let cfg: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("config.json"))?)?;
        let dec = &cfg["transf_decoder"]["config_dict"];
        let n_layers = dec["num_layers"].as_u64().context("decoder num_layers")? as usize;
        let heads = dec["num_attention_heads"].as_u64().context("decoder heads")? as usize;
        let hidden = dec["hidden_size"].as_u64().context("decoder hidden_size")? as usize;

        Ok(Self {
            encoder,
            decoder,
            frontend: Frontend { mel_filters, n_mels, window: padded_window() },
            tokenizer: Tokenizer::load(&dir.join("tokenizer.json"))?,
            start_id: gen["decoder_start_token_id"].as_i64().context("decoder_start_token_id")?,
            eos_id: gen["eos_token_id"].as_i64().context("eos_token_id")?,
            n_layers,
            heads,
            head_dim: hidden / heads,
        })
    }

    fn prompt_ids(&self, language: &str) -> Result<Vec<i64>> {
        let lang = format!("<|{language}|>");
        let pieces = [
            "<|startofcontext|>",
            "<|startoftranscript|>",
            "<|emo:undefined|>",
            lang.as_str(),
            lang.as_str(),
            "<|pnc|>",
            "<|noitn|>",
            "<|notimestamp|>",
            "<|nodiarize|>",
        ];
        let mut ids = vec![self.start_id];
        for p in pieces {
            ids.push(self.tokenizer.id(p)?);
        }
        Ok(ids)
    }

    /// Transcribe 16 kHz mono audio. Anything past 30 s is decoded in separate windows.
    pub fn transcribe(&mut self, audio: &[f32], language: &str) -> Result<String> {
        let mut parts: Vec<String> = Vec::new();
        for window in audio.chunks(MAX_WINDOW_SAMPLES) {
            if window.len() < MIN_SAMPLES {
                continue;
            }
            let text = self.transcribe_window(window, language)?;
            if !text.is_empty() {
                parts.push(text);
            }
        }
        Ok(parts.join(" "))
    }

    fn transcribe_window(&mut self, audio: &[f32], language: &str) -> Result<String> {
        let (mel, n_frames, valid) = self.frontend.features(audio);
        let features = ndarray::Array3::from_shape_vec((1, self.frontend.n_mels, n_frames), mel)?;
        let length = ndarray::Array1::from_vec(vec![valid as i64]);

        let (cross_k, cross_v) = {
            let outputs = self.encoder.run(inputs![
                "features" => TensorRef::from_array_view(features.view())?,
                "length" => TensorRef::from_array_view(length.view())?,
            ])?;
            let k: ArrayD<f32> = outputs.get("cross_k").ok_or_else(|| anyhow!("encoder has no cross_k"))?.try_extract_array()?.to_owned();
            let v: ArrayD<f32> = outputs.get("cross_v").ok_or_else(|| anyhow!("encoder has no cross_v"))?.try_extract_array()?.to_owned();
            (k, v)
        };

        let prompt = self.prompt_ids(language)?;
        let mut self_k = ArrayD::<f32>::zeros(IxDyn(&[self.n_layers, 1, self.heads, 0, self.head_dim]));
        let mut self_v = self_k.clone();
        let mut tokens = Array2::from_shape_vec((1, prompt.len()), prompt.clone())?;
        let mut positions = Array2::from_shape_vec((1, prompt.len()), (0..prompt.len() as i64).collect())?;
        let mut offset = prompt.len() as i64;
        let mut generated: Vec<i64> = Vec::new();

        for _ in 0..MAX_NEW_TOKENS {
            let next;
            {
                let outputs = self.decoder.run(inputs![
                    "tokens" => TensorRef::from_array_view(tokens.view())?,
                    "positions" => TensorRef::from_array_view(positions.view())?,
                    "self_k" => TensorRef::from_array_view(self_k.view())?,
                    "self_v" => TensorRef::from_array_view(self_v.view())?,
                    "cross_k" => TensorRef::from_array_view(cross_k.view())?,
                    "cross_v" => TensorRef::from_array_view(cross_v.view())?,
                ])?;
                let logits = outputs.get("logits").ok_or_else(|| anyhow!("decoder has no logits"))?.try_extract_array::<f32>()?;
                let shape = logits.shape().to_vec();
                let (steps, vocab) = (shape[1], shape[2]);
                let mut best = (0usize, f32::MIN);
                for v in 0..vocab {
                    let l = logits[[0, steps - 1, v]];
                    if l > best.1 {
                        best = (v, l);
                    }
                }
                next = best.0 as i64;
                self_k = outputs.get("new_self_k").ok_or_else(|| anyhow!("decoder has no new_self_k"))?.try_extract_array::<f32>()?.to_owned();
                self_v = outputs.get("new_self_v").ok_or_else(|| anyhow!("decoder has no new_self_v"))?.try_extract_array::<f32>()?.to_owned();
            }
            if next == self.eos_id {
                break;
            }
            generated.push(next);
            tokens = Array2::from_shape_vec((1, 1), vec![next])?;
            positions = Array2::from_shape_vec((1, 1), vec![offset])?;
            offset += 1;
        }
        Ok(self.tokenizer.decode(&generated))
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

    #[test]
    fn bf16_rounding_matches_truncation_with_ties_to_even() {
        assert_eq!(bf16_round(1.0), 1.0);
        // 1 + 2^-8 sits exactly between two bf16 values and rounds to the even one (1.0).
        assert_eq!(bf16_round(1.0 + 2f32.powi(-8)), 1.0);
        assert_eq!(bf16_round(1.0 + 2f32.powi(-7)), 1.0 + 2f32.powi(-7));
    }

    #[test]
    fn window_is_centred_and_zero_padded() {
        let w = padded_window();
        assert_eq!(w.len(), N_FFT);
        assert!(w[..56].iter().all(|v| *v == 0.0));
        assert!(w[456..].iter().all(|v| *v == 0.0));
        assert!(w[256] > 0.99);
    }

    #[test]
    fn npy_header_is_parsed() {
        let header = "{'descr': '<f4', 'fortran_order': False, 'shape': (2, 3), }";
        let mut padded = header.to_string();
        while (10 + padded.len() + 1) % 64 != 0 {
            padded.push(' ');
        }
        padded.push('\n');
        let mut bytes = b"\x93NUMPY\x01\x00".to_vec();
        bytes.extend((padded.len() as u16).to_le_bytes());
        bytes.extend(padded.as_bytes());
        for v in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0] {
            bytes.extend(v.to_le_bytes());
        }
        let (rows, cols, data) = read_npy_f32_2d(&bytes).unwrap();
        assert_eq!((rows, cols), (2, 3));
        assert_eq!(data, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn decode_skips_control_pieces_and_joins_byte_fallback() {
        let pieces = ["<|da|>", "\u{2581}K\u{e5}", "<0xC3>", "<0xB8>", "ge", "\u{2581}og", "<pad>"];
        let tok = Tokenizer {
            piece_to_id: pieces.iter().enumerate().map(|(i, p)| (p.to_string(), i as i64)).collect(),
            id_to_piece: pieces.iter().map(|p| p.to_string()).collect(),
        };
        assert_eq!(tok.decode(&[0, 1, 2, 3, 4, 5, 6]), "Kåøge og");
    }

    #[test]
    fn features_have_expected_shape_and_are_normalised() {
        let n_mels = 4;
        let bins = N_FFT / 2 + 1;
        let frontend = Frontend { mel_filters: vec![1.0 / bins as f32; n_mels * bins], n_mels, window: padded_window() };
        let audio: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.1).collect();
        let (mel, n_frames, valid) = frontend.features(&audio);
        assert_eq!((n_frames, valid), (101, 100));
        assert_eq!(mel.len(), n_mels * n_frames);
        let row = &mel[..valid];
        let mean = row.iter().sum::<f32>() / valid as f32;
        assert!(mean.abs() < 1e-3);
        assert_eq!(mel[valid], 0.0);
    }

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
