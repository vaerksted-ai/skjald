// Popover window showing the editable proposed action plan. Modeled on
// `dictation::hud::create_hud_window`, but a normal interactive window (no
// click-through/non-activating treatment - the popover needs real focus to
// edit the plan text).

use std::path::PathBuf;

use log::{info, warn};
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewUrl, WebviewWindowBuilder};

pub const POPOVER_LABEL: &str = "agent-command-popover";

const POPOVER_WIDTH: f64 = 360.0;
const POPOVER_HEIGHT: f64 = 420.0;

/// Create the popover window once at startup, hidden - shown via
/// `show_with_proposal` once a plan has been proposed.
pub fn create_popover_window<R: Runtime>(app: &AppHandle<R>) {
    if app.get_webview_window(POPOVER_LABEL).is_some() {
        return;
    }

    let builder = WebviewWindowBuilder::new(
        app,
        POPOVER_LABEL,
        WebviewUrl::App(PathBuf::from("agent-command-popover")),
    )
    .title("Agent Command")
    .inner_size(POPOVER_WIDTH, POPOVER_HEIGHT)
    .resizable(false)
    .decorations(false)
    .shadow(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .visible(false)
    .center();

    match builder.build() {
        Ok(_window) => info!("Agent Command: popover window created"),
        Err(e) => warn!("Agent Command: failed to create popover window: {}", e),
    }
}

/// Shows the popover pre-filled with a proposed plan, via the
/// `agent-command-proposal` event `page.tsx` listens for.
pub fn show_with_proposal<R: Runtime>(app: &AppHandle<R>, proposal: &str) {
    if let Some(window) = app.get_webview_window(POPOVER_LABEL) {
        let _ = window.emit("agent-command-proposal", proposal);
        let _ = window.show();
        let _ = window.set_focus();
    }
}

pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(POPOVER_LABEL) {
        let _ = window.hide();
    }
}
