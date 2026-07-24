pub mod client;
pub mod commands;
pub mod popover;
pub mod sidecar;

use tauri::{AppHandle, Runtime};

/// Called once during app setup: creates the (initially hidden) popover window
/// used to review/edit a proposed action plan before executing it.
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    popover::create_popover_window(app);
}
