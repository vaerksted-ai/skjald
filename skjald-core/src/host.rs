//! What the core needs from whatever is hosting it.
//!
//! The Tauri app implements this with `AppHandle::emit` and its path resolver; a Swift host
//! implements it as a callback interface. Core code that must push an event to the UI or find
//! a directory takes a `&dyn Host` instead of an `AppHandle`.

use std::path::PathBuf;

pub trait Host: Send + Sync {
    /// Push an event to the UI. `payload` is the JSON the Tauri event would carry.
    fn emit(&self, event: &str, payload: serde_json::Value);

    /// The app's data directory (database, meeting folders, models).
    fn app_data_dir(&self) -> PathBuf;
}
