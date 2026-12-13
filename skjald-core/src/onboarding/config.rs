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

/// What a "6 GB" iPhone reports, at least. Below it the large speech model is not the default.
pub const IOS_LARGE_SPEECH_MIN_MIB: u64 = 5 * 1024;
/// A device reporting this much or less is a "3 GB" device (iPhone XR, SE 2, 8, X, older iPads): the large speech model
/// is not offered there.
pub const IOS_SMALL_DEVICE_MAX_MIB: u64 = 3 * 1024;

/// iPhone and iPad: the speech model that is the default for this much memory. RAM is in MiB because devices report
/// less than their marketed size (a "6 GB" iPhone has about 5.6 GiB), the same thresholds as `recommend_ios_summary_model`.
/// Below a "6 GB" device the default is Whisper small in every language: the large model next to the speech detector and
/// the app is unmeasured on 4 GB phones, and an iPhone 13 was killed by iOS near 2 GB with the Danish engine loaded.
/// The large model stays one tap away under Models.
pub fn recommend_ios_transcript_engine(ram_mib: u64) -> (&'static str, &'static str) {
    if ram_mib >= IOS_LARGE_SPEECH_MIN_MIB {
        ("localWhisper", "large-v3-turbo-q5_0") // 6 GB and up
    } else {
        ("localWhisper", "small-q5_1") // 3-4 GB devices
    }
}

/// The same, for a person whose phone is set to `language`. The language no longer changes the default: a Danish phone with
/// 4 GB gets Whisper small like any other, and picks the large model under Models if it wants it.
pub fn recommend_ios_transcript_engine_for(ram_mib: u64, _language: &str) -> (&'static str, &'static str) {
    recommend_ios_transcript_engine(ram_mib)
}

/// Whether the large speech model should carry a warning where it is offered (Models): it is not the default below a
/// "6 GB" device, so choosing it there is a person's own call.
pub fn ios_large_speech_needs_warning(ram_mib: u64) -> bool {
    ram_mib < IOS_LARGE_SPEECH_MIN_MIB
}

/// The least RAM (MiB, as the device reports it) a speech model is offered on, or `None` for one that
/// runs on any supported device. Derived from the tiers above, not measured: the large turbo model is offered above
/// the 3 GB line, so that is its floor; the small one has none.
pub fn ios_min_ram_mib_for_transcript(name: &str) -> Option<u64> {
    match name {
        "large-v3-turbo-q5_0" => Some(IOS_SMALL_DEVICE_MAX_MIB),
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

    // Reported memory of real devices: iPhone XR / SE 2 ("3 GB") about 2.8 GiB, iPhone 13 ("4 GB") about 3.7 GiB,
    // iPhone 13 Pro ("6 GB") about 5.6 GiB, iPhone 15 Pro ("8 GB") about 7.5 GiB.
    #[test]
    fn tiers_are_pinned_by_reported_memory() {
        let (xr, thirteen, thirteen_pro, fifteen_pro) = (2900u64, 3800, 5700, 7700);
        // Below a "6 GB" device: small, in every language.
        for ram in [xr, thirteen] {
            for language in ["en-US", "da-DK", "da", "sv"] {
                assert_eq!(recommend_ios_transcript_engine_for(ram, language), ("localWhisper", "small-q5_1"), "{ram} {language}");
            }
        }
        // "6 GB" and up: the large model, whatever the language.
        for ram in [thirteen_pro, fifteen_pro] {
            for language in ["en-US", "da-DK"] {
                assert_eq!(recommend_ios_transcript_engine_for(ram, language), ("localWhisper", "large-v3-turbo-q5_0"));
            }
        }
        // The edges: just under and exactly at the "6 GB" line, and exactly 3 GiB.
        assert_eq!(recommend_ios_transcript_engine(5 * 1024 - 1), ("localWhisper", "small-q5_1"));
        assert_eq!(recommend_ios_transcript_engine(5 * 1024), ("localWhisper", "large-v3-turbo-q5_0"));
    }

    #[test]
    fn the_large_model_carries_a_warning_below_a_6_gb_device() {
        assert!(ios_large_speech_needs_warning(3800));
        assert!(!ios_large_speech_needs_warning(5700));
    }

    #[test]
    fn recommends_parakeet_without_gpu() {
        assert_eq!(
            recommend_transcript_engine(false),
            ("parakeet", DEFAULT_PARAKEET_MODEL)
        );
    }
}
