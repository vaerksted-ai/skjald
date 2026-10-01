//! Skjald's UI-agnostic core.
//!
//! Nothing in this crate may depend on `tauri`. The Tauri app wraps these functions in
//! `#[tauri::command]`s and a native (SwiftUI) host calls them through UniFFI.

pub mod host;
pub mod timeline;
