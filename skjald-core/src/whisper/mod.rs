//! On-device speech-to-text. Moved from the Tauri app's `whisper_engine` and audio decoding so the
//! SwiftUI app and the desktop app run the same inference.
//!
//! The pure parts (text cleanup, confidence, decoding, resampling, speech segments) always
//! compile. Everything that needs whisper.cpp is behind the `whisper` cargo feature, so a build
//! that does not want ggml stays light: `engine` (model + inference), `service` (live
//! transcription, import), `rest` ("transcribe the rest", "transcribe again").

pub mod audio;
pub mod carry_over;
pub mod confidence;
pub mod text;

#[cfg(feature = "whisper")]
pub mod engine;
#[cfg(feature = "whisper")]
pub mod rest;
#[cfg(feature = "whisper")]
pub mod service;

#[cfg(feature = "whisper")]
pub use service::WhisperService;
