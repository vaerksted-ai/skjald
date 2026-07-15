use std::path::PathBuf;

use log::{info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const HUD_LABEL: &str = "dictation-hud";

/// Logical size of the HUD window - fixed to fit the largest ("grown") visual state (mic
/// icon, waveform, label, and a small stop button), even though most of that space renders
/// nothing (and is invisible, since the window is `transparent(true)`) while idle and
/// un-hovered, when `page.tsx` collapses its content down to a slim bar. All grow/shrink
/// animation between states happens in CSS in `page.tsx`; this is a fixed, non-resizable
/// OS window - only its on-screen position is computed here.
const HUD_WIDTH: f64 = 195.0;
const HUD_HEIGHT: f64 = 100.0;

/// Height of a single language chip in the HUD's upward-growing language picker
/// (`page.tsx` renders "Auto-detect" plus each quick-select language as its own
/// separate rounded chip, matching the size of the grown Mic/Globe circles).
const HUD_PICKER_CHIP_HEIGHT: f64 = 36.0;

/// Vertical gap between stacked picker chips - mirrors `page.tsx`'s `gap-1.5` (6px).
const HUD_PICKER_CHIP_GAP: f64 = 6.0;

/// Breathing room between the bar and the picker's topmost chip, plus a small margin
/// above it, so the growing window doesn't clip the stack flush against its own edge.
const HUD_PICKER_MARGIN: f64 = 16.0;

/// Caps how tall the picker can grow regardless of quick-select list length - beyond
/// this, `page.tsx` makes the chip stack internally scrollable instead of growing the
/// OS window indefinitely.
const HUD_PICKER_MAX_VISIBLE_CHIPS: usize = 6;

/// Gap between the HUD and the top of the taskbar (Windows, via `taskbar_top_physical`
/// below) so it sits flush just above it rather than overlapping.
const HUD_TASKBAR_GAP: f64 = 6.0;

/// Fallback gap from the bottom of the monitor when the taskbar's exact bounds can't be
/// queried (macOS/Linux, or if the Windows lookup fails) - an estimate of a typical
/// taskbar/dock height plus `HUD_TASKBAR_GAP`.
const HUD_FALLBACK_BOTTOM_MARGIN: f64 = 54.0;

/// Create the HUD overlay window once at startup, hidden. Visibility is toggled per
/// dictation session (see `show_listening`/`hide` below) - unless the "always show HUD"
/// preference is on, in which case startup applies `show_idle` right after this to keep
/// the overlay visible in its idle (clickable mic) state between sessions too. In that
/// idle state the HUD renders a small clickable mic affordance (see
/// `frontend/src/app/dictation-hud/page.tsx`) so dictation can be started with a click,
/// not just the global hotkey.
pub fn create_hud_window<R: Runtime>(app: &AppHandle<R>) {
    if app.get_webview_window(HUD_LABEL).is_some() {
        return;
    }

    let mut builder = WebviewWindowBuilder::new(
        app,
        HUD_LABEL,
        WebviewUrl::App(PathBuf::from("dictation-hud")),
    )
    .title("Skjald Dictation")
    .inner_size(HUD_WIDTH, HUD_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .focused(false);

    if let Some((x, y)) = bottom_center_position(app) {
        builder = builder.position(x, y);
    } else {
        builder = builder.center();
    }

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

/// Grows or shrinks the HUD to make room for the upward-opening language picker
/// (`page.tsx`'s Globe chip), keeping the bottom edge and horizontal center anchored so
/// growth reads as the bar extending upward rather than jumping around the screen.
/// `language_count` is "Auto-detect" plus the user's quick-select languages; the picker
/// is capped at `HUD_PICKER_MAX_VISIBLE_CHIPS` and scrolls internally beyond that.
#[tauri::command]
pub fn set_dictation_hud_picker_open<R: Runtime>(
    app: AppHandle<R>,
    open: bool,
    language_count: usize,
) -> Result<(), String> {
    let Some(window) = app.get_webview_window(HUD_LABEL) else {
        return Ok(());
    };

    let target_height = if open {
        let visible = language_count.clamp(1, HUD_PICKER_MAX_VISIBLE_CHIPS) as f64;
        HUD_HEIGHT
            + HUD_PICKER_MARGIN
            + visible * HUD_PICKER_CHIP_HEIGHT
            + (visible - 1.0).max(0.0) * HUD_PICKER_CHIP_GAP
    } else {
        HUD_HEIGHT
    };

    window
        .set_size(tauri::LogicalSize::new(HUD_WIDTH, target_height))
        .map_err(|e| format!("Failed to resize dictation HUD: {}", e))?;

    if let Some((x, y)) = bottom_center_position_for(&app, target_height) {
        window
            .set_position(tauri::LogicalPosition::new(x, y))
            .map_err(|e| format!("Failed to reposition dictation HUD: {}", e))?;
    }

    Ok(())
}

/// Computes the logical top-left position that centers the HUD horizontally and anchors
/// it just above the taskbar/dock, so it reads as a slim bar sitting flush above it
/// rather than the OS-default top-left placement.
fn bottom_center_position<R: Runtime>(app: &AppHandle<R>) -> Option<(f64, f64)> {
    bottom_center_position_for(app, HUD_HEIGHT)
}

/// Same as `bottom_center_position`, but parameterized on window height so the language
/// picker (`set_dictation_hud_picker_open`) can grow the HUD upward while keeping its
/// bottom edge and horizontal center anchored in place.
fn bottom_center_position_for<R: Runtime>(app: &AppHandle<R>, height: f64) -> Option<(f64, f64)> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let origin_x = monitor.position().x as f64 / scale;
    let width = monitor.size().width as f64 / scale;
    let x = origin_x + (width - HUD_WIDTH) / 2.0;

    let y = match taskbar_top_physical() {
        Some(taskbar_top) => taskbar_top / scale - height - HUD_TASKBAR_GAP,
        None => {
            let origin_y = monitor.position().y as f64 / scale;
            let monitor_height = monitor.size().height as f64 / scale;
            origin_y + monitor_height - height - HUD_FALLBACK_BOTTOM_MARGIN
        }
    };

    Some((x, y))
}

/// Windows: the exact on-screen top edge of the taskbar, queried via its well-known
/// window class, so the HUD can sit flush just above it instead of guessing a fixed
/// margin that only holds for the default taskbar size/DPI/position.
#[cfg(target_os = "windows")]
fn taskbar_top_physical() -> Option<f64> {
    use windows::core::w;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowRect};

    unsafe {
        let hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        Some(rect.top as f64)
    }
}

#[cfg(not(target_os = "windows"))]
fn taskbar_top_physical() -> Option<f64> {
    None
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
