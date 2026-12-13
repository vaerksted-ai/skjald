//! Skjald's UI-agnostic core.
//!
//! Nothing in this crate may depend on `tauri`. The Tauri app wraps these functions in
//! `#[tauri::command]`s and a native (SwiftUI) host calls them through UniFFI.

pub mod audio_files;
pub mod custom_openai;
pub mod database;
pub mod diag;
pub mod dictionary;
pub mod foreground;
pub mod home;
pub mod host;
pub mod markers;
pub mod mirror;
pub mod native_download;
pub mod meeting_markdown;
pub mod partial;
pub mod processing;
pub mod professional;
pub mod timeline;
pub mod whisper;

// One module per native-app feature. Move a feature's logic out of the Tauri crate into its own
// module here (submodules are fine), so workstreams do not edit the same lines of this file.
pub mod ask;
pub mod engines;
pub mod calendar;
pub mod cloud;
pub mod importing;
pub mod lifecycle;
pub mod llm;
pub mod onboarding;
pub mod outcome;
pub mod recording;
pub mod sessions;
pub mod settings;
pub mod sharing;
pub mod sync;
pub mod watch;

#[cfg(test)]
pub mod test_support;

/// The schema. The migrations live here, with the queries that depend on them, so every host
/// (Tauri, Swift) opens the same database.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
