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

/// Recommends a transcript engine (provider, model) for a system with the given GPU
/// acceleration availability. Whisper large-v3-turbo needs a GPU to run at an acceptable
/// speed, so it's only recommended on GPU-accelerated builds; everyone else gets Parakeet,
/// which stays fast on CPU-only hardware.
pub fn recommend_transcript_engine(gpu_accelerated: bool) -> (&'static str, &'static str) {
    if gpu_accelerated {
        ("localWhisper", DEFAULT_WHISPER_MODEL)
    } else {
        ("parakeet", DEFAULT_PARAKEET_MODEL)
    }
}

/// iPhone and iPad: Whisper in a quantized size that fits next to the outcome model within the
/// app's memory ceiling. RAM is in MiB because devices report less than their marketed size
/// (a "6 GB" iPhone has about 5.6 GiB), the same thresholds as `recommend_ios_summary_model`.
pub fn recommend_ios_transcript_engine(ram_mib: u64) -> (&'static str, &'static str) {
    if ram_mib >= 5 * 1024 {
        ("localWhisper", "large-v3-turbo-q5_0") // 6 GB and up
    } else {
        ("localWhisper", "small-q5_1") // 3-4 GB devices
    }
}

/// The same, for a person whose phone is set to `language` ("da", "da-DK", "en"). Whisper small is weak at Danish, so a
/// Danish phone gets the large turbo model in its compact size (547 MB) whatever its RAM: the speech model is freed before
/// the outcome model runs, so the two never sit in memory together.
pub fn recommend_ios_transcript_engine_for(ram_mib: u64, language: &str) -> (&'static str, &'static str) {
    let danish = language.trim().to_ascii_lowercase().starts_with("da");
    if danish && ram_mib >= 3 * 1024 {
        ("localWhisper", "large-v3-turbo-q5_0")
    } else {
        recommend_ios_transcript_engine(ram_mib)
    }
}

/// The least RAM (MiB, as the device reports it) a speech model is offered on, or `None` for one that
/// runs on any supported device. Derived from the recommendation above, not measured: the large turbo
/// model is recommended from 3 GiB on a Danish phone, so that is its floor; the small one has none.
pub fn ios_min_ram_mib_for_transcript(name: &str) -> Option<u64> {
    match name {
        "large-v3-turbo-q5_0" => Some(3 * 1024),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_minimums_never_exclude_what_is_recommended() {
        for ram in [3800u64, 5700, 7800] {
            for language in ["en-US", "da-DK"] {
                let (_, model) = recommend_ios_transcript_engine_for(ram, language);
                assert!(ios_min_ram_mib_for_transcript(model).map_or(true, |min| ram >= min), "{model} at {ram}");
            }
        }
        assert_eq!(ios_min_ram_mib_for_transcript("small-q5_1"), None);
        assert_eq!(ios_min_ram_mib_for_transcript("large-v3-turbo-q5_0"), Some(3 * 1024));
    }

    #[test]
    fn recommends_whisper_when_gpu_accelerated() {
        assert_eq!(
            recommend_transcript_engine(true),
            ("localWhisper", DEFAULT_WHISPER_MODEL)
        );
    }

    #[test]
    fn iphones_get_whisper_sized_by_ram() {
        assert_eq!(recommend_ios_transcript_engine(3800), ("localWhisper", "small-q5_1"));
        assert_eq!(recommend_ios_transcript_engine(5700), ("localWhisper", "large-v3-turbo-q5_0"));
        assert_eq!(recommend_ios_transcript_engine(7800), ("localWhisper", "large-v3-turbo-q5_0"));
    }

    #[test]
    fn a_danish_phone_gets_the_better_whisper_even_with_little_ram() {
        assert_eq!(recommend_ios_transcript_engine_for(3800, "da-DK"), ("localWhisper", "large-v3-turbo-q5_0"));
        assert_eq!(recommend_ios_transcript_engine_for(3800, "da"), ("localWhisper", "large-v3-turbo-q5_0"));
        assert_eq!(recommend_ios_transcript_engine_for(3800, "en-US"), ("localWhisper", "small-q5_1"));
        assert_eq!(recommend_ios_transcript_engine_for(2000, "da"), ("localWhisper", "small-q5_1"));
    }

    #[test]
    fn recommends_parakeet_without_gpu() {
        assert_eq!(
            recommend_transcript_engine(false),
            ("parakeet", DEFAULT_PARAKEET_MODEL)
        );
    }
}
