//! Settings logic, moved out of the Tauri crate. Owned by the "settings" workstream.
//!
//! General (theme, language), Meetings (calendars), Notifications, Send to (destinations) and Privacy
//! (consent, retention, voices). Each submodule is the Tauri-free part of what a `#[tauri::command]`
//! in the desktop app wraps; both the Tauri commands and the native app call these.

pub mod consent;
pub mod destinations;
pub mod kv;
pub mod notifications;
pub mod response_detail;
pub mod retention;
pub mod store;
pub mod voices;
pub mod privacy;
pub mod vocabulary;
pub mod people;
