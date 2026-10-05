//! Work that needs the GPU cannot run while the app is in the background on iOS (Metal refuses
//! it). Such work waits for the app to come back instead of failing. The flag, the epoch and the
//! waiting live in `skjald_core::foreground` (shared with the native app); the webview reports the
//! flag through `notifications::outcome_ready::set_app_foreground`.

pub use skjald_core::foreground::*;
