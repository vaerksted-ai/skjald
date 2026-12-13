//! Whisper inference: loading a model (GPU choice included) and turning samples into scored text.
//! Moved from the Tauri app's `whisper_engine` (the model *download* half lives in `onboarding`).
//! Blocking by design: callers run it on their own thread (`spawn_blocking` or the recording
//! worker), so no async runtime is needed here.

use super::confidence::{summarize, LineConfidence, ScoredToken};
use super::text::{clean_repetitive_text, is_prompt_echo};
use anyhow::{anyhow, Result};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

/// The GPU backend this build was compiled with (cargo features `metal`, `cuda`, `vulkan`,
/// `hipblas`; none is CPU only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Metal,
    Cuda,
    Vulkan,
    HipBlas,
    Cpu,
}

impl Backend {
    pub fn compiled() -> Self {
        if cfg!(feature = "cuda") {
            Backend::Cuda
        } else if cfg!(feature = "vulkan") {
            Backend::Vulkan
        } else if cfg!(feature = "hipblas") {
            Backend::HipBlas
        } else if cfg!(feature = "metal") {
            Backend::Metal
        } else {
            Backend::Cpu
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Backend::Metal => "Metal",
            Backend::Cuda => "CUDA",
            Backend::Vulkan => "Vulkan",
            Backend::HipBlas => "HIP BLAS",
            Backend::Cpu => "CPU",
        }
    }
}

/// Whether this machine can run the compiled backend. ggml's Metal backend refuses Intel and AMD
/// GPUs (every state would fall back to the CPU after paying for a Metal init), and the iOS
/// Simulator's Metal is not what ggml expects, so Metal is asked for only on Apple silicon and
/// real iPhones. CUDA, Vulkan and HIP trust the build.
pub fn gpu_usable(backend: Backend) -> bool {
    match backend {
        Backend::Cpu => false,
        Backend::Metal => {
            if cfg!(target_os = "ios") {
                !(cfg!(target_abi = "sim") || cfg!(target_arch = "x86_64"))
            } else {
                cfg!(all(target_os = "macos", target_arch = "aarch64"))
            }
        }
        Backend::Cuda | Backend::Vulkan | Backend::HipBlas => true,
    }
}

/// How a model runs on this machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    pub use_gpu: bool,
    pub flash_attn: bool,
    pub beam_size: i32,
    pub temperature: f32,
    pub threads: i32,
}

impl Tuning {
    /// Beam search is the quality setting and costs time: three beams where a GPU does the work,
    /// greedy decoding on a bare CPU (an iPhone without Metal, the Simulator).
    pub fn detect() -> Self {
        let backend = Backend::compiled();
        let use_gpu = gpu_usable(backend);
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        // On a GPU the CPU only feeds it; on the CPU alone, leave a core for the rest of the app.
        let threads = if use_gpu { cores.min(4) } else { cores.saturating_sub(1).clamp(2, 8) };
        Tuning {
            use_gpu,
            // Flash attention cuts memory and time on fast GPUs; kept to the Mac (as the Tauri app
            // does for its high tiers) until it is measured on a phone.
            flash_attn: use_gpu && matches!(backend, Backend::Metal | Backend::Cuda) && cfg!(target_os = "macos"),
            beam_size: if use_gpu { 3 } else { 1 },
            temperature: if use_gpu { 0.2 } else { 0.4 },
            threads: threads as i32,
        }
    }

    pub fn label(&self) -> String {
        let backend = Backend::compiled();
        if !self.use_gpu {
            return "CPU".to_string();
        }
        if self.flash_attn {
            format!("{} with flash attention", backend.as_str())
        } else {
            backend.as_str().to_string()
        }
    }
}

/// One utterance, transcribed.
#[derive(Debug, Clone, Default)]
pub struct ScoredText {
    /// Cleaned text; empty for silence, noise, or when aborted.
    pub text: String,
    pub confidence: Option<LineConfidence>,
    /// ISO 639-1 code Whisper detected, when it can say.
    pub language: Option<String>,
}

struct Loaded {
    path: String,
    ctx: Arc<WhisperContext>,
}

/// A Whisper model held in memory. Cheap to share (`Arc`); loading is the expensive part.
pub struct WhisperEngine {
    loaded: Mutex<Option<Loaded>>,
    tuning: Tuning,
}

unsafe extern "C" fn abort_requested(user_data: *mut std::ffi::c_void) -> bool {
    (*(user_data as *const AtomicBool)).load(Ordering::Relaxed)
}

impl Default for WhisperEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WhisperEngine {
    pub fn new() -> Self {
        // whisper.cpp and Metal log straight to stderr, bypassing Rust logging.
        std::env::set_var("GGML_METAL_LOG_LEVEL", "1");
        std::env::set_var("WHISPER_LOG_LEVEL", "1");
        WhisperEngine { loaded: Mutex::new(None), tuning: Tuning::detect() }
    }

    pub fn with_tuning(tuning: Tuning) -> Self {
        let engine = Self::new();
        WhisperEngine { tuning, ..engine }
    }

    pub fn tuning(&self) -> Tuning {
        self.tuning
    }

    /// Loads the model file at `path` (a no-op when it is the one already loaded).
    pub fn load(&self, path: &Path) -> Result<()> {
        let key = path.to_string_lossy().to_string();
        let mut slot = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|l| l.path == key) {
            return Ok(());
        }
        if !path.is_file() {
            return Err(anyhow!("The speech model is not on this device ({})", path.display()));
        }
        // Drop the old model first: two resident at once would double the memory.
        *slot = None;
        let mut params = WhisperContextParameters::default();
        params.use_gpu = self.tuning.use_gpu;
        params.flash_attn = self.tuning.flash_attn;
        params.gpu_device = 0;
        log::info!("whisper: loading {} on {}", path.display(), self.tuning.label());
        let ctx = WhisperContext::new_with_params(&key, params)
            .map_err(|e| anyhow!("Failed to load the speech model: {e}"))?;
        *slot = Some(Loaded { path: key, ctx: Arc::new(ctx) });
        Ok(())
    }

    pub fn unload(&self) -> bool {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).take().is_some()
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// The path of the loaded model.
    pub fn loaded_path(&self) -> Option<String> {
        self.loaded.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| l.path.clone())
    }

    /// Transcribes 16 kHz mono samples. `language` is a code ("da"), `None` or "auto" to detect,
    /// "auto-translate" to translate to English. `abort` stops it within a moment: whisper polls it
    /// between graph computations. An aborted call returns empty text, not an error.
    pub fn transcribe(
        &self,
        samples: &[f32],
        language: Option<&str>,
        initial_prompt: Option<&str>,
        abort: Option<&Arc<AtomicBool>>,
    ) -> Result<ScoredText> {
        let aborted = || abort.is_some_and(|f| f.load(Ordering::Relaxed));
        if aborted() {
            return Ok(ScoredText::default());
        }
        let ctx = self
            .loaded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|l| l.ctx.clone())
            .ok_or_else(|| anyhow!("No speech model is loaded"))?;

        let mut params = FullParams::new(SamplingStrategy::BeamSearch {
            beam_size: self.tuning.beam_size,
            patience: 1.0,
        });
        let (code, translate) = match language {
            Some("auto") | None => (None, false),
            Some("auto-translate") => (None, true),
            Some(l) => (Some(l), false),
        };
        params.set_language(code);
        params.set_translate(translate);
        if let Some(p) = initial_prompt.filter(|p| !p.is_empty()) {
            params.set_initial_prompt(p);
        }
        // Timestamp tokens off: whisper.cpp's "single timestamp ending - skip entire chunk" rule
        // drops complete, valid text. The segmenter already gives the times.
        params.set_no_timestamps(true);
        params.set_token_timestamps(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_suppress_blank(true);
        params.set_suppress_non_speech_tokens(true);
        params.set_temperature(self.tuning.temperature);
        params.set_max_initial_ts(1.0);
        params.set_entropy_thold(2.4);
        params.set_logprob_thold(-1.0);
        // 0.55 keeps quiet speech while still rejecting hallucinated silence.
        params.set_no_speech_thold(0.55);
        params.set_max_len(200);
        params.set_single_segment(false);
        params.set_n_threads(self.tuning.threads);
        if let Some(flag) = abort {
            // `flag` outlives `state.full` below; whisper reads it through a raw pointer.
            unsafe {
                params.set_abort_callback(Some(abort_requested));
                params.set_abort_callback_user_data(Arc::as_ptr(flag) as *mut std::ffi::c_void);
            }
        }

        let mut state = ctx.create_state().map_err(|e| anyhow!("whisper state: {e}"))?;
        if let Err(e) = state.full(params, samples) {
            if aborted() {
                return Ok(ScoredText::default());
            }
            return Err(anyhow!("Transcription failed: {e}"));
        }
        let count = state.full_n_segments().map_err(|e| anyhow!("whisper segments: {e}"))?;
        let first_special = ctx.token_eot();
        let mut text = String::new();
        let mut scored: Vec<ScoredToken> = Vec::new();
        for i in 0..count {
            let Ok(segment) = state.full_get_segment_text_lossy(i) else { continue };
            if let Ok(n) = state.full_n_tokens(i) {
                let mut first_piece = true;
                for t in 0..n {
                    let Ok(id) = state.full_get_token_id(i, t) else { continue };
                    if id >= first_special {
                        continue;
                    }
                    let (Ok(piece), Ok(prob)) = (state.full_get_token_text_lossy(i, t), state.full_get_token_prob(i, t))
                    else {
                        continue;
                    };
                    // A segment always starts a new word, whether or not whisper wrote the space.
                    if first_piece && !piece.starts_with(char::is_whitespace) {
                        scored.push(ScoredToken::new(format!(" {piece}"), prob));
                    } else {
                        scored.push(ScoredToken::new(piece, prob));
                    }
                    first_piece = false;
                }
            }
            let trimmed = segment.trim();
            if !trimmed.is_empty() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(trimmed);
            }
        }
        let cleaned = clean_repetitive_text(text.trim());
        // Nothing was said and the model read the hint list (saved words, invite names) back: no line.
        let cleaned = if initial_prompt.is_some_and(|p| is_prompt_echo(&cleaned, p)) {
            log::debug!("whisper: dropped a line that only repeats the hint list");
            String::new()
        } else {
            cleaned
        };
        let confidence = if cleaned.is_empty() { None } else { summarize(&scored, &cleaned) };
        let detected = if cleaned.is_empty() {
            None
        } else {
            let id = state.full_lang_id_from_state().ok();
            id.and_then(|id| whisper_rs::get_lang_str(id).map(str::to_string))
        };
        Ok(ScoredText { text: cleaned, confidence, language: detected })
    }
}
