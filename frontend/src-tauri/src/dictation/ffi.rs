//! iOS-only FFI surface letting native Swift code - specifically the `QuickDictationIntent`
//! App Intent backing the Action Button / Shortcuts integration
//! (`gen/apple/Sources/skjald/QuickDictationIntent.swift`) - drive a one-shot dictation
//! session without going through Tauri's webview JS `invoke()` bridge, since the intent may
//! run while the webview isn't loaded or focused. `AppHandle` is decoupled from webview
//! visibility, so once `set_app_handle` has been called from `lib.rs`'s `.setup()`, these
//! functions work regardless of what the webview is doing.
//!
//! Declared to Swift via the plain-C header `gen/apple/Sources/skjald/bindings/dictation_ffi.h`
//! (not `bindings.h`, which C++-namespaces its declarations in a way Swift's bridging-header
//! importer can't parse).

use std::ffi::{c_char, CString};

use log::error;
use once_cell::sync::OnceCell;
use tauri::{AppHandle, Wry};

use super::commands;

static APP_HANDLE: OnceCell<AppHandle<Wry>> = OnceCell::new();

/// Called once from `lib.rs`'s `.setup()` after the app is built.
pub(crate) fn set_app_handle(app: AppHandle<Wry>) {
    let _ = APP_HANDLE.set(app);
}

/// Converts an arbitrary Rust string into an owned C string, stripping interior NUL bytes
/// rather than failing outright - both call sites below use this for user-facing text (a
/// transcript or an error message) that should never fail to cross the FFI boundary just
/// because of a stray embedded NUL.
fn to_owned_c_string(s: &str) -> *mut c_char {
    let sanitized = if s.contains('\0') { s.replace('\0', "") } else { s.to_string() };
    CString::new(sanitized).unwrap_or_default().into_raw()
}

#[no_mangle]
pub extern "C" fn skjald_quick_dictation_is_active() -> bool {
    commands::is_dictation_active()
}

/// Returns NULL on success. On failure, returns an owned, NUL-terminated C string describing
/// what went wrong (already active/starting, or the session failed to start) - the caller must
/// pass it to `skjald_free_string` exactly once.
#[no_mangle]
pub extern "C" fn skjald_quick_dictation_start() -> *mut c_char {
    let Some(app) = APP_HANDLE.get() else {
        let msg = "App handle not initialized yet";
        error!("Dictation FFI: {}", msg);
        return to_owned_c_string(msg);
    };
    let app = app.clone();
    match tauri::async_runtime::block_on(commands::quick_dictation_start(app)) {
        Ok(()) => std::ptr::null_mut(),
        Err(e) => {
            error!("Dictation FFI: start failed: {}", e);
            to_owned_c_string(&e)
        }
    }
}

/// Always returns an owned, NUL-terminated C string - the caller must pass it to
/// `skjald_free_string` exactly once. `out_ok` (if non-NULL) is set to `true` on success, in
/// which case the string is the transcript (possibly empty, meaning no speech was detected -
/// distinct from failure, which a single "NULL on error" sentinel can't express). On failure
/// `out_ok` is set to `false` and the string describes what went wrong.
///
/// # Safety
/// `out_ok`, if non-NULL, must point to a valid, writable `bool`.
#[no_mangle]
pub unsafe extern "C" fn skjald_quick_dictation_stop(out_ok: *mut bool) -> *mut c_char {
    let set_ok = |ok: bool| {
        if !out_ok.is_null() {
            unsafe { *out_ok = ok };
        }
    };

    let Some(app) = APP_HANDLE.get() else {
        let msg = "App handle not initialized yet";
        error!("Dictation FFI: {}", msg);
        set_ok(false);
        return to_owned_c_string(msg);
    };
    let app = app.clone();
    match tauri::async_runtime::block_on(commands::quick_dictation_stop(app)) {
        Ok(text) => {
            set_ok(true);
            to_owned_c_string(&text)
        }
        Err(e) => {
            error!("Dictation FFI: stop failed: {}", e);
            set_ok(false);
            to_owned_c_string(&e)
        }
    }
}

/// # Safety
/// `ptr` must be a pointer previously returned by `skjald_quick_dictation_stop`, must not have
/// already been freed, and must not be used again after this call.
#[no_mangle]
pub unsafe extern "C" fn skjald_free_string(ptr: *mut c_char) {
    if ptr.is_null() {
        return;
    }
    drop(CString::from_raw(ptr));
}
