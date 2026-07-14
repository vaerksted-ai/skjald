/// Application configuration constants
///
/// Centralized definitions for default models and settings.
/// Used across database initialization, import, and retranscription.

/// Default Whisper model for transcription when no preference is configured.
/// This is the recommended balance of accuracy and speed.
pub const DEFAULT_WHISPER_MODEL: &str = "large-v3-turbo";

/// Default Parakeet model for transcription when no preference is configured.
/// This is the quantized version optimized for speed.
pub const DEFAULT_PARAKEET_MODEL: &str = "parakeet-tdt-0.6b-v3-int8";

/// Whisper model catalog with metadata for all supported models.
/// Used by both WhisperEngine::discover_models() and discover_models_standalone().
///
/// Format: (name, filename, size_mb, accuracy, speed, description)
pub const WHISPER_MODEL_CATALOG: &[(&str, &str, u32, &str, &str, &str)] = &[
    // Standard f16 models (full precision)
    ("tiny", "ggml-tiny.bin", 74, "Decent", "Very Fast", "Fastest processing, good for real-time use"),
    ("base", "ggml-base.bin", 142, "Good", "Fast", "Good balance of speed and accuracy"),
    ("small", "ggml-small.bin", 466, "Good", "Medium", "Better accuracy, moderate speed"),
    ("medium", "ggml-medium.bin", 1463, "High", "Slow", "High accuracy for professional use"),
    ("large-v3-turbo", "ggml-large-v3-turbo.bin", 1549, "High", "Medium", "Best accuracy with improved speed"),
    ("large-v3", "ggml-large-v3.bin", 2951, "High", "Slow", "Most Accurate, latest large model"),

    // Q5_1 quantized models (balanced speed/accuracy, slightly better quality than Q5_0)
    ("tiny-q5_1", "ggml-tiny-q5_1.bin", 31, "Decent", "Very Fast", "Quantized tiny model, ~50% faster processing"),
    ("base-q5_1", "ggml-base-q5_1.bin", 57, "Good", "Fast", "Quantized base model, good speed/accuracy balance"),
    ("small-q5_1", "ggml-small-q5_1.bin", 181, "Good", "Fast", "Quantized small model, faster than f16 version"),

    // Q5_0 quantized models (balanced speed/accuracy)
    ("medium-q5_0", "ggml-medium-q5_0.bin", 514, "High", "Medium", "Quantized medium model, professional quality"),
    ("large-v3-turbo-q5_0", "ggml-large-v3-turbo-q5_0.bin", 547, "High", "Medium", "Quantized large model, best balance"),
    ("large-v3-q5_0", "ggml-large-v3-q5_0.bin", 1031, "High", "Slow", "Quantized large model, high accuracy"),
];

/// Recommends a transcript engine (provider, model) for a system described by the given
/// capabilities. Whisper large-v3-turbo needs a GPU to run at an acceptable speed, so it's
/// only recommended on macOS (Metal) or CUDA-accelerated Windows builds; everyone else gets
/// Parakeet, which stays fast on CPU-only hardware.
pub fn recommend_transcript_engine(is_macos: bool, is_windows_with_cuda: bool) -> (&'static str, &'static str) {
    if is_macos || is_windows_with_cuda {
        ("localWhisper", DEFAULT_WHISPER_MODEL)
    } else {
        ("parakeet", DEFAULT_PARAKEET_MODEL)
    }
}

/// Recommends a transcript engine (provider, model) for the system this binary is running on,
/// using compile-time platform/GPU feature flags (the same signals `WhisperCompiledBackend`
/// uses) rather than runtime hardware probing.
pub fn recommend_transcript_engine_for_current_system() -> (&'static str, &'static str) {
    let is_macos = cfg!(target_os = "macos");
    let is_windows_with_cuda = cfg!(target_os = "windows") && cfg!(feature = "cuda");
    recommend_transcript_engine(is_macos, is_windows_with_cuda)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommends_whisper_on_macos() {
        assert_eq!(
            recommend_transcript_engine(true, false),
            ("localWhisper", DEFAULT_WHISPER_MODEL)
        );
    }

    #[test]
    fn recommends_whisper_on_windows_with_cuda() {
        assert_eq!(
            recommend_transcript_engine(false, true),
            ("localWhisper", DEFAULT_WHISPER_MODEL)
        );
    }

    #[test]
    fn recommends_parakeet_without_gpu() {
        assert_eq!(
            recommend_transcript_engine(false, false),
            ("parakeet", DEFAULT_PARAKEET_MODEL)
        );
    }
}
