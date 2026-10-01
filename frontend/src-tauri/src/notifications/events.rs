//! Notifications the core raises from events other modules already emit, so those modules
//! need no notification code of their own:
//!
//! - `import-complete` -> "<title> is imported" (Settings > Notifications > Import finished)
//! - `recording-session-event` `interruption_began` -> "Recording paused by a call"
//!   (Settings > Notifications > Recording paused by a call, `show_recording_paused`)
//!
//! Both only fire while the app is not in front; in front, the screen already says it.

use crate::notifications::commands::NotificationManagerState;
use crate::notifications::outcome_ready::is_foreground;
use crate::notifications::types::{Notification, NotificationPriority, NotificationTimeout, NotificationType};
use log::{info, warn};
use tauri::{AppHandle, Listener, Manager, Runtime};

/// Copy for a finished import. `title` is the imported meeting's title.
pub fn import_finished_copy(title: &str) -> (String, String) {
    let title = title.trim();
    let name = if title.is_empty() { "Your import" } else { title };
    (format!("{} is imported", name), "The transcript is ready to read.".to_string())
}

pub const PAUSED_BY_CALL_TITLE: &str = "Recording paused by a call";
pub const PAUSED_BY_CALL_BODY: &str = "Open Skjald to resume it.";

async fn show<R: Runtime>(app: &AppHandle<R>, notification: Notification) {
    let Some(state) = app.try_state::<NotificationManagerState<R>>() else {
        warn!("notifications::events: manager not available");
        return;
    };
    let guard = state.read().await;
    match guard.as_ref() {
        Some(manager) => {
            if let Err(e) = manager.show_notification(notification).await {
                warn!("notifications::events: failed to show notification: {}", e);
            }
        }
        None => warn!("notifications::events: manager not initialised yet"),
    }
}

/// Call once at startup.
pub fn listen<R: Runtime>(app: &AppHandle<R>) {
    let import_app = app.clone();
    app.listen("import-complete", move |event| {
        if is_foreground() {
            return;
        }
        let title = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|v| v.get("title").and_then(|t| t.as_str().map(str::to_owned)))
            .unwrap_or_default();
        let (title, body) = import_finished_copy(&title);
        let notification = Notification::new(title, body, NotificationType::ImportFinished)
            .with_priority(NotificationPriority::Normal)
            .with_timeout(NotificationTimeout::Default);
        let app = import_app.clone();
        tauri::async_runtime::spawn(async move { show(&app, notification).await });
    });

    let session_app = app.clone();
    app.listen(crate::recording_session::EVENT, move |event| {
        if is_foreground() {
            return;
        }
        let kind = serde_json::from_str::<serde_json::Value>(event.payload())
            .ok()
            .and_then(|v| v.get("kind").and_then(|k| k.as_str().map(str::to_owned)));
        if kind.as_deref() != Some("interruption_began") {
            return;
        }
        let notification = Notification::new(PAUSED_BY_CALL_TITLE, PAUSED_BY_CALL_BODY, NotificationType::RecordingPaused)
            .with_priority(NotificationPriority::High)
            .with_timeout(NotificationTimeout::Default);
        let app = session_app.clone();
        tauri::async_runtime::spawn(async move { show(&app, notification).await });
    });
    info!("notifications::events: listening for import-complete and recording interruptions");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_copy_names_the_meeting() {
        assert_eq!(import_finished_copy("Kunde call").0, "Kunde call is imported");
        assert_eq!(import_finished_copy("  ").0, "Your import is imported");
    }
}
