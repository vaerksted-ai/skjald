/// Application configuration constants
///
/// The defaults, the Whisper catalogue and the by-RAM recommendations moved to skjald-core
/// (`onboarding::config`) so the native app shares them. This file keeps the part that needs the
/// running system (GPU, RAM) and re-exports the rest from its old path.
pub use skjald_core::onboarding::config::{
    recommend_ios_transcript_engine, recommend_transcript_engine, DEFAULT_PARAKEET_MODEL,
    DEFAULT_WHISPER_MODEL, WHISPER_MODEL_CATALOG,
};

/// Recommends a transcript engine (provider, model) for the system this binary is running on.
///
/// GPU availability comes from `whisper_gpu_usable`, which is the same decision the Whisper
/// engine makes for `use_gpu`: the compiled backend (Metal/CUDA/Vulkan/HipBlas) *and* the
/// hardware. The build alone is not enough: every macOS build is a Metal build, but an Intel
/// Mac has no GPU Whisper can use and runs large-v3-turbo at ~35 s per chunk.
///
/// iOS is Metal-accelerated like macOS and gets Whisper, not Parakeet: Parakeet ignores the
/// language setting and its Danish is weak, while Whisper honours it (see
/// `recommend_ios_transcript_engine` for the size by device RAM).
pub fn recommend_transcript_engine_for_current_system() -> (&'static str, &'static str) {
    #[cfg(target_os = "ios")]
    {
        let ram_mib = {
            use sysinfo::System;
            let mut sys = System::new();
            sys.refresh_memory();
            sys.total_memory() / (1024 * 1024)
        };
        return recommend_ios_transcript_engine(ram_mib);
    }

    #[cfg(not(target_os = "ios"))]
    recommend_transcript_engine(crate::whisper_engine::whisper_gpu_usable())
}
