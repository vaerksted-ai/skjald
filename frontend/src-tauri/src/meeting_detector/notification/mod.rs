// Native, platform-specific notifications with real independently-clickable action
// buttons. Kept separate from `crate::notifications` (which wraps `tauri-plugin-notification`
// for plain non-actionable toasts) because desktop action buttons aren't supported by that
// plugin on any platform and need raw platform FFI instead.

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "ios")]
pub mod ios;

// iOS notification-action → capture handoff (T10 of the
// session-recording-lifecycle bet). Cross-platform Tauri command so the
// JS-layer notification handler can call it without a `platform ===
// 'ios'` gate; the intent write goes through StateStore either way.
pub mod ios_intent;

#[cfg(target_os = "windows")]
pub use windows::show_meeting_notification;

#[cfg(target_os = "macos")]
pub use macos::show_meeting_notification;

#[cfg(target_os = "linux")]
pub use linux::show_meeting_notification;

#[cfg(target_os = "ios")]
pub use ios::show_meeting_notification;
