//! Skjald's UI-agnostic core.
//!
//! Nothing in this crate may depend on `tauri`. The Tauri app wraps these functions in
//! `#[tauri::command]`s and a native (SwiftUI) host calls them through UniFFI.

pub mod audio_files;
pub mod custom_openai;
pub mod database;
pub mod host;
pub mod markers;
pub mod partial;
pub mod processing;
pub mod timeline;

#[cfg(test)]
pub mod test_support;

/// The schema. The migrations live here, with the queries that depend on them, so every host
/// (Tauri, Swift) opens the same database.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
