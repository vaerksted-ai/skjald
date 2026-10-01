use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use log::{info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const HUD_LABEL: &str = "dictation-hud";

/// Logical size of the HUD window - fixed to fit the largest possible visual state: the
/// grown mic/globe row *and* the language picker fully expanded to `HUD_PICKER_MAX_VISIBLE_CHIPS`
/// chips. Most of that space renders nothing (and is invisible, since the window is
/// `transparent(true)`) most of the time, when `page.tsx` collapses its content down to a
/// slim bar or a closed picker. All grow/shrink animation between states happens purely in
/// CSS in `page.tsx`; this window is created once at this fixed size and never resized
/// again - a native `set_size` call is a single, unanimated OS repaint, so resizing the
/// real window to match an open/closed picker would always read as a jump no matter how
/// the CSS inside it is animated. Only its on-screen position is computed here.
const HUD_WIDTH: f64 = 195.0;
const HUD_HEIGHT: f64 = 100.0;

/// Height of a single language chip in the HUD's upward-opening language picker
/// (`page.tsx` renders "Auto-detect" plus each quick-select language as its own
/// separate rounded chip, matching the size of the grown Mic/Globe circles).
const HUD_PICKER_CHIP_HEIGHT: f64 = 36.0;

/// Vertical gap between stacked picker chips - mirrors `page.tsx`'s `gap-1.5` (6px).
const HUD_PICKER_CHIP_GAP: f64 = 6.0;

/// Breathing room between the bar and the picker's topmost chip, plus a small margin
/// above it, so the picker doesn't clip flush against the window's own top edge.
const HUD_PICKER_MARGIN: f64 = 16.0;

/// Caps how tall the picker can grow regardless of quick-select list length - beyond
/// this, `page.tsx` makes the chip stack internally scrollable instead of growing
/// indefinitely.
const HUD_PICKER_MAX_VISIBLE_CHIPS: usize = 6;

/// Total window height: the base bar plus room for the picker fully expanded to
/// `HUD_PICKER_MAX_VISIBLE_CHIPS` chips. See `HUD_WIDTH`/`HUD_HEIGHT` doc comment for why
/// the window is sized to this once, up front, instead of resized at runtime.
const HUD_MAX_HEIGHT: f64 = HUD_HEIGHT
    + HUD_PICKER_MARGIN
    + HUD_PICKER_MAX_VISIBLE_CHIPS as f64 * HUD_PICKER_CHIP_HEIGHT
    + (HUD_PICKER_MAX_VISIBLE_CHIPS - 1) as f64 * HUD_PICKER_CHIP_GAP;

/// Gap between the HUD and the top of the taskbar (Windows, via `taskbar_top_physical`
/// below) so it sits flush just above it rather than overlapping.
const HUD_TASKBAR_GAP: f64 = 6.0;

/// Last-resort gap from the bottom of the monitor, used only when neither the Windows
/// taskbar lookup nor the monitor's work area yields usable bounds - an estimate of a
/// typical taskbar/dock height plus `HUD_TASKBAR_GAP`. Note this is smaller than a
/// default macOS Dock, so it's a genuine fallback rather than a good macOS default.
const HUD_FALLBACK_BOTTOM_MARGIN: f64 = 54.0;

/// Create the HUD overlay window once at startup, hidden. Visibility is toggled per
/// dictation session (see `show_listening`/`hide` below) - unless the "always show HUD"
/// preference is on, in which case startup applies `show_idle` right after this to keep
/// the overlay visible in its idle (clickable mic) state between sessions too. In that
/// idle state the HUD renders a small clickable mic affordance (see
/// `frontend/src/app/dictation-hud/page.tsx`) so dictation can be started with a click,
/// not just the global hotkey.
/// No-op on iOS: the HUD is a borderless always-on-top overlay built with desktop-only
/// `WebviewWindowBuilder` options (`decorations`, `always_on_top`, `skip_taskbar`, ...) that
/// do not exist on mobile. It exists to accompany push-to-talk dictation into *other* apps,
/// which iOS forbids anyway (see the gating in dictation/mod.rs and text_insert.rs), so the
/// window has nothing to do there. The rest of this module's show_*/hide entry points stay
/// compiled - they look the window up by label and no-op when it is absent, which keeps the
/// ~13 call sites across lib.rs, app_preferences.rs and commands.rs free of cfg noise.
#[cfg(target_os = "ios")]
pub fn create_hud_window<R: Runtime>(_app: &AppHandle<R>) {}

#[cfg(not(target_os = "ios"))]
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
    .inner_size(HUD_WIDTH, HUD_MAX_HEIGHT)
    .resizable(false)
    .decorations(false)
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

    // A see-through window needs Tauri's macOS private API, which the Mac App Store build leaves out
    // (and that build never creates this window anyway - see `dictation::init`).
    #[cfg(not(feature = "mas"))]
    {
        builder = builder.transparent(true);
    }

    match builder.build() {
        Ok(window) => {
            apply_non_activating_style(&window);
            enable_click_through(&window);
            info!("Dictation: HUD window created");
        }
        Err(e) => {
            warn!("Dictation: failed to create HUD window: {}", e);
        }
    }
}

/// Computes the logical top-left position that centers the HUD horizontally and anchors
/// it just above the taskbar/dock, so it reads as a slim bar sitting flush above it
/// rather than the OS-default top-left placement. The window is always sized to
/// `HUD_MAX_HEIGHT` (see its doc comment), so this position is computed once at window
/// creation and never needs to move again - `page.tsx` grows/shrinks its visible content
/// within the window via CSS instead.
fn bottom_center_position<R: Runtime>(app: &AppHandle<R>) -> Option<(f64, f64)> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let origin_x = monitor.position().x as f64 / scale;
    let width = monitor.size().width as f64 / scale;
    let x = origin_x + (width - HUD_WIDTH) / 2.0;

    // The monitor's work area excludes the dock/taskbar and menu bar, so its bottom edge
    // is the same "top of the taskbar" anchor `taskbar_top_physical` reports on Windows.
    // `monitor.size()` deliberately isn't used here: on macOS it's the *full* screen
    // including the strip the Dock occupies, so anchoring to it puts the HUD underneath
    // the Dock (which draws above ordinary always-on-top windows, hiding it entirely).
    let work_area = monitor.work_area();
    let work_area_bottom = work_area.position.y as f64 + work_area.size.height as f64;

    let y = match taskbar_top_physical() {
        Some(taskbar_top) => taskbar_top / scale - HUD_MAX_HEIGHT - HUD_TASKBAR_GAP,
        None if work_area.size.height > 0 => {
            work_area_bottom / scale - HUD_MAX_HEIGHT - HUD_TASKBAR_GAP
        }
        // Last resort, only if the work area comes back degenerate: guess a typical
        // dock/taskbar height off the full monitor bounds.
        None => {
            let origin_y = monitor.position().y as f64 / scale;
            let monitor_height = monitor.size().height as f64 / scale;
            origin_y + monitor_height - HUD_MAX_HEIGHT - HUD_FALLBACK_BOTTOM_MARGIN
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

/// Last hot-rect `page.tsx` reported via `set_dictation_hud_hot_rect`: the logical,
/// window-relative bounding box of whatever's actually visible right now (the slim bar, the
/// grown hover state, or the open picker) - the one region of the window that should still
/// accept clicks. `None` until the frontend reports one after mount.
#[cfg(target_os = "windows")]
static HUD_HOT_RECT: std::sync::Mutex<Option<(f64, f64, f64, f64)>> = std::sync::Mutex::new(None);

/// Mirrors the window's current `set_ignore_cursor_events` state, so
/// `spawn_click_through_watcher` only pays for a `GetCursorPos` call while click-through is
/// actually active, and `set_dictation_hud_passthrough` can flip back to click-through
/// immediately on `mouseleave` instead of waiting for the next poll tick.
#[cfg(target_os = "windows")]
static HUD_PASSTHROUGH: AtomicBool = AtomicBool::new(true);

/// Windows: without this, the HUD's full `HUD_WIDTH` x `HUD_MAX_HEIGHT` rectangle - almost
/// entirely invisible padding around the small bar/picker `page.tsx` actually renders -
/// swallows every click that lands on it in *any* application, for as long as it's shown.
/// CSS `pointer-events: none` (see `page.tsx`) only affects hit-testing *within* the
/// webview; it has no effect at the OS level. Flip the window to ignore cursor events by
/// default instead (true native click-through) and re-enable hit-testing only while the
/// cursor is actually over the currently-visible content, via `spawn_click_through_watcher`.
#[cfg(target_os = "windows")]
fn enable_click_through<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    let _ = window.set_ignore_cursor_events(true);
    spawn_click_through_watcher(window.clone());
}

#[cfg(not(target_os = "windows"))]
fn enable_click_through<R: Runtime>(_window: &tauri::WebviewWindow<R>) {}

/// Polls the global cursor position to detect it entering the last-reported hot-rect. This
/// only handles *entering*: a window that's ignoring cursor events never receives mouse
/// events from the OS in the first place, so there's no "cursor moved over me" notification
/// to react to instead - polling is the only option. Leaving is detected instantly rather
/// than by polling, via the webview's own `mouseleave` once hit-testing is back on (see
/// `set_dictation_hud_passthrough`).
#[cfg(target_os = "windows")]
fn spawn_click_through_watcher<R: Runtime>(window: tauri::WebviewWindow<R>) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(30));
        loop {
            interval.tick().await;

            if !HUD_PASSTHROUGH.load(Ordering::SeqCst) {
                continue;
            }
            let Some((rx, ry, rw, rh)) = *HUD_HOT_RECT.lock().unwrap() else {
                continue;
            };
            if rw <= 0.0 || rh <= 0.0 || !window.is_visible().unwrap_or(false) {
                continue;
            }
            let Some((cursor_x, cursor_y)) = global_cursor_pos_physical() else {
                continue;
            };
            let Ok(scale) = window.scale_factor() else {
                continue;
            };
            let Ok(pos) = window.inner_position() else {
                continue;
            };

            let hot_left = pos.x as f64 + rx * scale;
            let hot_top = pos.y as f64 + ry * scale;
            let (cursor_x, cursor_y) = (cursor_x as f64, cursor_y as f64);

            if cursor_x >= hot_left
                && cursor_x <= hot_left + rw * scale
                && cursor_y >= hot_top
                && cursor_y <= hot_top + rh * scale
            {
                let _ = window.set_ignore_cursor_events(false);
                HUD_PASSTHROUGH.store(false, Ordering::SeqCst);
            }
        }
    });
}

#[cfg(target_os = "windows")]
fn global_cursor_pos_physical() -> Option<(i32, i32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point).ok()? };
    Some((point.x, point.y))
}

/// Tracks whether dictation and/or an active meeting recording currently need the HUD
/// window visible - the two sources are independent (a meeting can be recording while
/// dictation is idle, or vice versa), so neither can unconditionally show/hide the window
/// without risking stomping on the other's reason to keep it on screen. `sync_visibility`
/// below is the single place that reconciles both into one show/hide decision.
static DICTATION_WANTS_HUD: AtomicBool = AtomicBool::new(false);
static MEETING_WANTS_HUD: AtomicBool = AtomicBool::new(false);

fn sync_visibility<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        if DICTATION_WANTS_HUD.load(Ordering::SeqCst) || MEETING_WANTS_HUD.load(Ordering::SeqCst) {
            let _ = window.show();
        } else {
            let _ = window.hide();
        }
    }
    // Unlike the dictation-driven show/hide paths (`show_idle`/`show_listening`/`hide`),
    // `set_meeting_hud_active` can flip this window's visibility without ever emitting a
    // `dictation-hud-state` event - dictation can stay idle for a meeting's entire
    // recording. That means the frontend's own passthrough reset (tied to the
    // idle/non-idle DOM identity change in page.tsx) never fires here. If the cursor
    // happened to be over the HUD when the click-through watcher last disabled
    // `ignore_cursor_events`, it would stay disabled - silently swallowing clicks across
    // the window's mostly-invisible bounds next time it's shown - until dictation was
    // used. Force the safe default back on every reconciliation instead.
    restore_passthrough(app);
}

/// Shows the HUD in its neutral "idle" state - used when the "always show HUD" preference
/// is enabled, so the overlay stays visible outside of active dictation sessions too.
pub fn show_idle<R: Runtime>(app: &AppHandle<R>) {
    DICTATION_WANTS_HUD.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "idle");
    }
    sync_visibility(app);
}

pub fn show_listening<R: Runtime>(app: &AppHandle<R>) {
    DICTATION_WANTS_HUD.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.emit("dictation-hud-state", "listening");
    }
    sync_visibility(app);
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
/// HUD" preference is off, so the overlay only appears during an active session (or while
/// a meeting recording still wants it visible, via `sync_visibility` below).
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    DICTATION_WANTS_HUD.store(false, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        // Reset dictation's own state even if the window stays visible because a meeting
        // is still active, so a stale "transcribing" pill doesn't linger next to the
        // meeting badge after dictation itself has actually finished.
        let _ = window.emit("dictation-hud-state", "idle");
    }
    sync_visibility(app);
}

/// Tells the HUD whether an active meeting recording wants the window visible,
/// independent of dictation's own visibility needs (see `DICTATION_WANTS_HUD`/
/// `MEETING_WANTS_HUD` above). Icon selection, flash timing, and pin/hover behavior are
/// entirely owned by the frontend (`page.tsx`) - this command's only job is visibility.
#[tauri::command]
pub async fn set_meeting_hud_active<R: Runtime>(app: AppHandle<R>, active: bool) -> Result<(), String> {
    MEETING_WANTS_HUD.store(active, Ordering::SeqCst);
    sync_visibility(&app);
    Ok(())
}

/// Live bounding box (logical, window-relative) of whatever `page.tsx` currently has
/// visible - called on mount and on every resize (hover growth, picker open/close, meeting
/// badge, level meter) - see `spawn_click_through_watcher`'s use of it. A no-op on
/// macOS/Linux, which don't get the click-through treatment yet (see `enable_click_through`).
#[tauri::command]
pub async fn set_dictation_hud_hot_rect(x: f64, y: f64, width: f64, height: f64) -> Result<(), String> {
    update_hot_rect(x, y, width, height);
    Ok(())
}

#[cfg(target_os = "windows")]
fn update_hot_rect(x: f64, y: f64, width: f64, height: f64) {
    if let Ok(mut rect) = HUD_HOT_RECT.lock() {
        *rect = Some((x, y, width, height));
    }
}

#[cfg(not(target_os = "windows"))]
fn update_hot_rect(_x: f64, _y: f64, _width: f64, _height: f64) {}

/// Called from `page.tsx`'s `onMouseLeave` once the cursor truly leaves the visible
/// content, so the window goes back to ignoring cursor events immediately instead of
/// waiting on the next poll tick (which only ever looks for the cursor *entering* the hot
/// rect - see `spawn_click_through_watcher`).
#[tauri::command]
pub async fn set_dictation_hud_passthrough<R: Runtime>(app: AppHandle<R>, passthrough: bool) -> Result<(), String> {
    if passthrough {
        restore_passthrough(&app);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn restore_passthrough<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(HUD_LABEL) {
        let _ = window.set_ignore_cursor_events(true);
    }
    HUD_PASSTHROUGH.store(true, Ordering::SeqCst);
}

#[cfg(not(target_os = "windows"))]
fn restore_passthrough<R: Runtime>(_app: &AppHandle<R>) {}
