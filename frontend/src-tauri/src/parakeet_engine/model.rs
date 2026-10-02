//! The Parakeet ONNX model wrapper (preprocessor, encoder, TDT decoder). Moved to `skjald-core`
//! (`engines::parakeet::model`), where the native app shares it; re-exported so this module's path
//! is unchanged.

pub use skjald_core::engines::parakeet::model::*;
