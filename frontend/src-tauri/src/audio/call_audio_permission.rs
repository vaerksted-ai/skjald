//! Call-audio permission status for Settings > Recording ("Call audio: Recorded").
//!
//! Which permission gates call audio in this code
//! ----------------------------------------------
//! On macOS the system/call audio path is `SystemAudioCapture::start_system_audio_capture`
//! -> `CoreAudioCapture` (`audio/capture/core_audio.rs`): a global Core Audio *process tap*
//! (`AudioHardwareCreateProcessTap`) inside a private aggregate device. That is gated by the
//! macOS 14.4+ "System Audio Recording Only" TCC service (`kTCCServiceAudioCapture`, the one
//! `NSAudioCaptureUsageDescription` describes). It is NOT gated by Screen Recording: nothing
//! in this crate uses ScreenCaptureKit (`SCStream`), so `CGPreflightScreenCaptureAccess`
//! would report the wrong permission. Denied audio capture does not fail: the tap delivers
//! silence.
//!
//! There is no public preflight API for that service. We use the same private
//! `TCCAccessPreflight` entry point Apple's own sample tooling relies on, resolved at runtime
//! with `dlopen`/`dlsym` so a missing symbol degrades to "unknown" instead of a link error.
//! It returns 0 = authorized, 1 = denied, anything else = not determined. When it is
//! unavailable we fall back to a persisted marker (`call_audio.requested_at` in
//! `app_settings`), so "false and never asked" is `notRequested` and "asked" is `denied`.
//!
//! iOS/iPadOS are mic-only and Windows/Linux have no such permission: `unsupported`.

use crate::state::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

pub const REQUESTED_AT_KEY: &str = "call_audio.requested_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CallAudioStatus {
    Granted,
    Denied,
    NotRequested,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallAudioPermission {
    pub supported: bool,
    pub status: CallAudioStatus,
}

impl CallAudioPermission {
    fn from_status(status: CallAudioStatus) -> Self {
        Self { supported: status != CallAudioStatus::Unsupported, status }
    }
}

/// What the OS preflight could tell us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preflight {
    Granted,
    Denied,
    /// Not determined yet, or the preflight API was unavailable.
    Unknown,
}

/// Pure status derivation. `Denied` from the OS is authoritative; `Unknown` falls back to
/// the persisted "we asked" marker.
pub fn derive_status(supported: bool, preflight: Preflight, requested_before: bool) -> CallAudioStatus {
    if !supported {
        return CallAudioStatus::Unsupported;
    }
    match preflight {
        Preflight::Granted => CallAudioStatus::Granted,
        Preflight::Denied => CallAudioStatus::Denied,
        // The Mac App Store build has no way to read the real answer (the only preflight is a private
        // call), so once macOS has asked it assumes the person said yes. Reporting "denied" there would
        // show "Calls will not be recorded" for good, even to someone who pressed Allow.
        Preflight::Unknown if requested_before && cfg!(feature = "mas") => CallAudioStatus::Granted,
        Preflight::Unknown if requested_before => CallAudioStatus::Denied,
        Preflight::Unknown => CallAudioStatus::NotRequested,
    }
}

#[cfg(all(target_os = "macos", not(feature = "mas")))]
mod tcc {
    use super::Preflight;
    use std::ffi::{c_char, c_int, c_void, CStr};

    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_NOW: c_int = 2;

    type PreflightFn = unsafe extern "C" fn(service: *const c_void, options: *const c_void) -> c_int;

    pub fn audio_capture_preflight() -> Preflight {
        unsafe {
            let path = CStr::from_bytes_with_nul_unchecked(
                b"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC\0",
            );
            let handle = dlopen(path.as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return Preflight::Unknown;
            }
            let sym = dlsym(handle, b"TCCAccessPreflight\0".as_ptr() as *const c_char);
            if sym.is_null() {
                return Preflight::Unknown;
            }
            let preflight: PreflightFn = std::mem::transmute(sym);
            let service = core_foundation::string::CFString::new("kTCCServiceAudioCapture");
            use core_foundation::base::TCFType;
            match preflight(service.as_concrete_TypeRef() as *const c_void, std::ptr::null()) {
                0 => Preflight::Granted,
                1 => Preflight::Denied,
                _ => Preflight::Unknown,
            }
        }
    }
}

#[cfg(all(target_os = "macos", not(feature = "mas")))]
fn os_preflight() -> Preflight {
    tcc::audio_capture_preflight()
}

// The Mac App Store build does not call the private TCC preflight; it relies on the marker saved
// when the permission was requested (see `status_from`).
#[cfg(any(not(target_os = "macos"), feature = "mas"))]
fn os_preflight() -> Preflight {
    Preflight::Unknown
}

const SUPPORTED: bool = cfg!(target_os = "macos");

async fn requested_before(state: &AppState) -> bool {
    crate::retention::get_setting(state.db_manager.pool(), REQUESTED_AT_KEY)
        .await
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
}

async fn current(state: &AppState) -> CallAudioPermission {
    if !SUPPORTED {
        return CallAudioPermission::from_status(CallAudioStatus::Unsupported);
    }
    let asked = requested_before(state).await;
    CallAudioPermission::from_status(derive_status(SUPPORTED, os_preflight(), asked))
}

#[tauri::command]
pub async fn api_get_call_audio_permission(state: State<'_, AppState>) -> Result<CallAudioPermission, String> {
    Ok(current(&state).await)
}

/// Ask macOS for System Audio Recording. The prompt is triggered by actually starting a
/// Core Audio process tap (there is no public request API for this service), which is the
/// exact operation recording performs. If the answer is still "denied" afterwards (macOS
/// never re-prompts), open System Settings > Privacy & Security > Audio Capture.
#[tauri::command]
pub async fn api_request_call_audio_permission(state: State<'_, AppState>) -> Result<CallAudioPermission, String> {
    if !SUPPORTED {
        return Ok(CallAudioPermission::from_status(CallAudioStatus::Unsupported));
    }

    #[cfg(target_os = "macos")]
    {
        // Blocking: creating the tap can wait on the system prompt.
        let _ = tokio::task::spawn_blocking(|| {
            if let Ok(capture) = crate::audio::capture::CoreAudioCapture::new() {
                // Starting IO is what makes macOS show the prompt on some releases.
                if let Ok(stream) = capture.stream() {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    drop(stream);
                }
            }
        })
        .await;
    }

    let pool = state.db_manager.pool();
    if let Err(e) = crate::retention::set_setting(pool, REQUESTED_AT_KEY, &chrono::Utc::now().to_rfc3339()).await {
        log::warn!("call_audio: could not persist requested marker: {}", e);
    }

    let result = current(&state).await;

    #[cfg(target_os = "macos")]
    if result.status == CallAudioStatus::Denied {
        if let Err(e) = crate::utils::open_system_settings("Privacy_AudioCapture".to_string()).await {
            log::warn!("call_audio: {}", e);
        }
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_wins() {
        for p in [Preflight::Granted, Preflight::Denied, Preflight::Unknown] {
            for asked in [false, true] {
                assert_eq!(derive_status(false, p, asked), CallAudioStatus::Unsupported);
            }
        }
    }

    #[test]
    fn granted_regardless_of_marker() {
        assert_eq!(derive_status(true, Preflight::Granted, false), CallAudioStatus::Granted);
        assert_eq!(derive_status(true, Preflight::Granted, true), CallAudioStatus::Granted);
    }

    #[test]
    fn os_denied_is_authoritative() {
        assert_eq!(derive_status(true, Preflight::Denied, false), CallAudioStatus::Denied);
        assert_eq!(derive_status(true, Preflight::Denied, true), CallAudioStatus::Denied);
    }

    #[test]
    fn unknown_uses_marker() {
        assert_eq!(derive_status(true, Preflight::Unknown, false), CallAudioStatus::NotRequested);
        assert_eq!(derive_status(true, Preflight::Unknown, true), CallAudioStatus::Denied);
    }

    #[test]
    fn json_is_camel_case() {
        let v = serde_json::to_value(CallAudioPermission::from_status(CallAudioStatus::NotRequested)).unwrap();
        assert_eq!(v, serde_json::json!({ "supported": true, "status": "notRequested" }));
        let v = serde_json::to_value(CallAudioPermission::from_status(CallAudioStatus::Unsupported)).unwrap();
        assert_eq!(v, serde_json::json!({ "supported": false, "status": "unsupported" }));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn os_preflight_does_not_crash() {
        println!("audio capture preflight: {:?}", os_preflight());
    }
}
