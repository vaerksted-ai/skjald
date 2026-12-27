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
//! It returns 0 = authorized, 1 = denied, anything else = not determined, which is
//! `notRequested` even if an earlier build asked: macOS will prompt again. Only when the call
//! is unavailable do we fall back to a persisted marker (`call_audio.requested_at` in
//! `app_settings`), so "never asked" is `notRequested` and "asked" is `denied`.
//!
//! `TCCAccessPreflight` caches its first answer for the life of the process, so a grant given
//! while the app runs would never be seen. The status is therefore read by a short-lived child
//! copy of this executable (`PREFLIGHT_ARG`, handled first thing in `main`).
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
    /// macOS has no answer for this build: asking will show the prompt.
    NotDetermined,
    /// The preflight API was unavailable.
    Unknown,
}

/// Pure status derivation. What the OS says is authoritative; `Unknown` falls back to the
/// persisted "we asked" marker.
pub fn derive_status(supported: bool, preflight: Preflight, requested_before: bool) -> CallAudioStatus {
    if !supported {
        return CallAudioStatus::Unsupported;
    }
    match preflight {
        Preflight::Granted => CallAudioStatus::Granted,
        Preflight::Denied => CallAudioStatus::Denied,
        Preflight::NotDetermined => CallAudioStatus::NotRequested,
        Preflight::Unknown if requested_before => CallAudioStatus::Denied,
        Preflight::Unknown => CallAudioStatus::NotRequested,
    }
}

#[cfg(target_os = "macos")]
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
                _ => Preflight::NotDetermined,
            }
        }
    }
}

/// Asks this process. Cached by TCC after the first call.
#[cfg(target_os = "macos")]
fn os_preflight() -> Preflight {
    tcc::audio_capture_preflight()
}

const PREFLIGHT_ARG: &str = "--preflight-call-audio";
const EXIT_GRANTED: i32 = 10;
const EXIT_DENIED: i32 = 11;
const EXIT_UNKNOWN: i32 = 12;
const EXIT_NOT_DETERMINED: i32 = 13;

fn exit_code(preflight: Preflight) -> i32 {
    match preflight {
        Preflight::Granted => EXIT_GRANTED,
        Preflight::Denied => EXIT_DENIED,
        Preflight::Unknown => EXIT_UNKNOWN,
        Preflight::NotDetermined => EXIT_NOT_DETERMINED,
    }
}

fn from_exit_code(code: Option<i32>) -> Option<Preflight> {
    match code? {
        EXIT_GRANTED => Some(Preflight::Granted),
        EXIT_DENIED => Some(Preflight::Denied),
        EXIT_UNKNOWN => Some(Preflight::Unknown),
        EXIT_NOT_DETERMINED => Some(Preflight::NotDetermined),
        _ => None,
    }
}

/// Call first in `main`: if this process was started only to read the permission, answers
/// with the exit code and never returns.
pub fn answer_preflight_if_asked() {
    if std::env::args().nth(1).as_deref() == Some(PREFLIGHT_ARG) {
        std::process::exit(exit_code(os_preflight()));
    }
}

/// The permission as it stands now, from a fresh process. Falls back to this process's
/// (possibly cached) answer if the child cannot be run.
#[cfg(target_os = "macos")]
async fn fresh_preflight() -> Preflight {
    let child = async {
        let status = tokio::process::Command::new(std::env::current_exe().ok()?)
            .arg(PREFLIGHT_ARG)
            .kill_on_drop(true)
            .status()
            .await
            .ok()?;
        from_exit_code(status.code())
    };
    match tokio::time::timeout(std::time::Duration::from_secs(5), child).await {
        Ok(Some(preflight)) => preflight,
        _ => {
            log::warn!("call_audio: could not read the permission in a child process");
            os_preflight()
        }
    }
}

#[cfg(not(target_os = "macos"))]
async fn fresh_preflight() -> Preflight {
    os_preflight()
}

#[cfg(not(target_os = "macos"))]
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
    CallAudioPermission::from_status(derive_status(SUPPORTED, fresh_preflight().await, asked))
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
        for p in [Preflight::Granted, Preflight::Denied, Preflight::NotDetermined, Preflight::Unknown] {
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
    fn not_determined_can_be_asked_whatever_the_marker_says() {
        assert_eq!(derive_status(true, Preflight::NotDetermined, false), CallAudioStatus::NotRequested);
        assert_eq!(derive_status(true, Preflight::NotDetermined, true), CallAudioStatus::NotRequested);
    }

    #[test]
    fn unknown_uses_marker() {
        assert_eq!(derive_status(true, Preflight::Unknown, false), CallAudioStatus::NotRequested);
        assert_eq!(derive_status(true, Preflight::Unknown, true), CallAudioStatus::Denied);
    }

    #[test]
    fn preflight_survives_the_exit_code() {
        for p in [Preflight::Granted, Preflight::Denied, Preflight::NotDetermined, Preflight::Unknown] {
            assert_eq!(from_exit_code(Some(exit_code(p))), Some(p));
        }
        // A crash or an ordinary exit is no answer.
        assert_eq!(from_exit_code(Some(0)), None);
        assert_eq!(from_exit_code(None), None);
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
