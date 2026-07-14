use std::path::PathBuf;

use log::{info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const HUD_LABEL: &str = "dictation-hud";

/// Create the HUD overlay window once at startup, hidden. Visibility is toggled per
/// dictation session (see `show_listening`/`hide` below) - unless the "always show HUD"
/// preference is on, in which case startup applies `show_idle` right after this to keep
/// the overlay visible in its idle (clickable mic) state between sessions too. In that
/// idle state the HUD renders a small clickable mic affordance (see
/// `frontend/src/app/dictation-hud/page.tsx`) so dictation can be started with a click,
/// not just the global hotkey.
///
/// Sized to fit the largest ("grown") visual state - mic icon, waveform, label, and a
/// small stop button - even though most of that space renders nothing (and is invisible,
/// since the window is `transparent(true)`) while idle. All grow/shrink animation between
/// states happens in CSS in `page.tsx`; this is a fixed, non-resizable OS window.
pub fn create_hud_window<R: Runtime>(app: &AppHandle<R>) {
    if app.get_webview_window(HUD_LABEL).is_some() {
        return;
    }

    let builder = WebviewWindowBuilder::new(
        app,
        HUD_LABEL,
        WebviewUrl::App(PathBuf::from("dictation-hud")),
    )
    .title("Skjald Dictation")
    .inner_size(340.0, 88.0)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false);

    match builder.build() {
        Ok(window) => {
            apply_non_activating_style(&window);
            info!("Dictation: HUD window created");
        }
        Err(e) => {
            warn!("Dictation: failed to create HUD window: {}", e);
        }
    }
}

/// Windows: Tauri's `focused(false)`/`focusable(false)` builder options are documented
/// as unreliable on Windows, so apply WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW to the raw HWND
/// directly, which reliably prevents the overlay from stealing focus/keyboard input.
#[cfg(target_os = "windows")]
fn apply_non_activating_style<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };

    // tauri's `hwnd()` returns an HWND from whichever `windows` crate version
    // tauri-runtime-wry pins internally (currently 0.61.x), which is a different,
    // nominally-incompatible type from the `windows` 0.62.x crate we depend on
    // directly for `uiautomation` compatibility. Both versions define HWND
    // identically as a newtype over `*mut c_void`, so convert through that raw
    // pointer field rather than requiring the two crate versions to match.
    let hwnd = match window.hwnd() {
        Ok(hwnd) => windows::Win32::Foundation::HWND(hwnd.0),
        Err(e) => {
            warn!("Dictation: failed to get HUD window handle: {}", e);
            return;
        }
    };

    unsafe {
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = current | (WS_EX_NOACTIVATE.0 as isize) | (WS_EX_TOOLWINDOW.0 as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
    }
}

/// macOS/Linux: no non-activating-panel treatment yet. On macOS, true non-activating
/// behavior would require converting the window to an NSPanel (e.g. via the
/// community `tauri-nspanel` crate) with an explicit NSWindowStyleMaskNonactivatingPanel
/// style mask - not yet integrated. The builder's `focused(false)`/`always_on_top(true)`
/// options above are a best-effort fallback until that's added.
#[cfg(not(target_os = "windows"))]
fn apply_non_activating_style<R: Runtime>(_window: &tauri::WebviewWindow<R>) {}

/// Shows the HUD in its neutral "idle" state - used when the "always show HUD" preference
/// is enabled, so the overlay stays visible outside of active dictation sessions too.
pub fn show_idle<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "idle");
        let _ = window.show();
    }
}

pub fn show_listening<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "listening");
        let _ = window.show();
    }
}

/// Switches an already-shown HUD into the hands-free hint state (latched listening -
/// keeps running with hands off the keyboard until the hold/hands-free chord is
/// pressed again). Doesn't re-show/focus the window since `show_listening` already did.
pub fn show_listening_handsfree<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "listening-handsfree");
    }
}

pub fn show_transcribing<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "transcribing");
    }
}

/// Hides the HUD entirely - used when a dictation session finishes and the "always show
/// HUD" preference is off, so the overlay only appears during an active session.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.hide();
    }
}
