// Platform-specific window enumeration for meeting detection.
// Mirrors audio/devices/platform/mod.rs: each module returns only raw OS data
// (`RawWindowInfo`); signature matching lives in `meeting_detector::signatures`.

#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "ios")]
pub mod ios;

#[cfg(target_os = "windows")]
pub use windows::enumerate_windows;

#[cfg(target_os = "macos")]
pub use macos::enumerate_windows;

#[cfg(target_os = "linux")]
pub use linux::enumerate_windows;

#[cfg(target_os = "ios")]
pub use ios::enumerate_windows;
