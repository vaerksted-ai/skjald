//! Apple Calendar through EventKit (iOS and macOS): the calendars already on the device, read-only, with no
//! sign-in. `tauri-plugin-eventkit` does the reading; these commands wrap it for the webview and
//! keep one preference, whether Skjald uses the device's calendars at all.
//!
//! iOS (a Swift plugin) and the Mac (`eventkit_mac.rs`, objc2) cannot revoke a permission from
//! inside the app, so "Disconnect" only turns the use off here; the person turns the permission
//! itself off in iOS Settings or System Settings.
//!
//! Every command exists on every platform so the frontend can call it unconditionally: elsewhere
//! (Windows, Linux) `eventkit_status` says `{ supported: false }` and the event list is empty.

use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};

const ENABLED_KEY: &str = "apple_calendar_enabled";
/// How far ahead Home, reminders and the watch look, as the Google and Outlook sources do.
#[cfg(any(target_os = "ios", target_os = "macos"))]
const WINDOW_DAYS: i64 = 14;

/// Whether the person has Skjald use the device's calendars. Absent means yes once the
/// permission is granted: granting it is the consent.
fn enabled<R: Runtime>(app: &AppHandle<R>) -> bool {
    use tauri_plugin_store::StoreExt;
    app.store("app_preferences.json")
        .ok()
        .and_then(|store| store.get(ENABLED_KEY))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

fn set_enabled<R: Runtime>(app: &AppHandle<R>, on: bool) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;
    let store = app.store("app_preferences.json").map_err(|e| e.to_string())?;
    store.set(ENABLED_KEY, Value::Bool(on));
    store.save().map_err(|e| e.to_string())
}

/// `{ supported, state, enabled }`. `state` is `not_determined`, `authorized`, `write_only`,
/// `denied` or `restricted`; `enabled` is the preference.
fn answer<R: Runtime>(app: &AppHandle<R>, state: &str) -> Value {
    json!({ "supported": true, "state": state, "enabled": enabled(app) })
}

#[tauri::command]
pub async fn eventkit_status<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_eventkit::EventKitExt;
        let handle = app.clone();
        let status = tauri::async_runtime::spawn_blocking(move || handle.eventkit().status())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return Ok(answer(&app, &status.state));
    }
    #[cfg(target_os = "macos")]
    {
        let state = tauri::async_runtime::spawn_blocking(crate::eventkit_mac::status)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(answer(&app, state));
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        let _ = app;
        Ok(json!({ "supported": false }))
    }
}

/// Asks for the permission if it has not been asked for, and turns the use on. Answers like
/// `eventkit_status`.
#[tauri::command]
pub async fn eventkit_connect<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_eventkit::EventKitExt;
        let handle = app.clone();
        let status = tauri::async_runtime::spawn_blocking(move || {
            let current = handle.eventkit().status()?;
            if current.state == "not_determined" {
                handle.eventkit().request_access()
            } else {
                Ok(current)
            }
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if status.state == "authorized" {
            set_enabled(&app, true)?;
        }
        return Ok(answer(&app, &status.state));
    }
    #[cfg(target_os = "macos")]
    {
        let state = tauri::async_runtime::spawn_blocking(|| {
            let current = crate::eventkit_mac::status();
            if current == "not_determined" {
                crate::eventkit_mac::request_access()
            } else {
                Ok(current)
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        if state == "authorized" {
            set_enabled(&app, true)?;
        }
        return Ok(answer(&app, state));
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        let _ = app;
        Ok(json!({ "supported": false }))
    }
}

/// Stops using the device's calendars. The permission stays; the system settings are where it goes.
#[tauri::command]
pub async fn eventkit_disconnect<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    set_enabled(&app, false)
}

/// One upcoming event from the device's calendars, whichever platform read it.
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub struct AppleEvent {
    pub summary: String,
    pub start: String,
    pub end: String,
    pub meeting_link: Option<String>,
    pub location: Option<String>,
    pub attendees: Vec<String>,
}

/// The next `limit` timed events that have not ended, soonest first. Empty when the use is
/// switched off or the permission is not given. Shared by the command and the Mac reminder poller.
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub async fn upcoming<R: Runtime>(app: &AppHandle<R>, limit: usize) -> Result<Vec<AppleEvent>, String> {
    if !enabled(app) {
        return Ok(Vec::new());
    }
    let now = chrono::Utc::now();
    let from_ms = now.timestamp_millis();
    let to_ms = (now + chrono::Duration::days(WINDOW_DAYS)).timestamp_millis();
    let limit = limit.min(200);

    #[cfg(target_os = "ios")]
    let events: Vec<AppleEvent> = {
        use tauri_plugin_eventkit::EventKitExt;
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || handle.eventkit().events(from_ms, to_ms, limit as u32))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?
            .events
            .into_iter()
            .map(|e| AppleEvent {
                summary: e.summary,
                start: e.start,
                end: e.end,
                meeting_link: e.meeting_link,
                location: e.location,
                attendees: e.attendees,
            })
            .collect()
    };
    #[cfg(target_os = "macos")]
    let events: Vec<AppleEvent> =
        tauri::async_runtime::spawn_blocking(move || crate::eventkit_mac::events(from_ms, to_ms, limit))
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| AppleEvent {
                summary: e.summary,
                start: e.start,
                end: e.end,
                meeting_link: e.meeting_link,
                location: e.location,
                attendees: e.attendees,
            })
            .collect();

    // Skip what is already over (an event that started earlier today and ended).
    Ok(events
        .into_iter()
        .filter(|e| chrono::DateTime::parse_from_rfc3339(&e.end).map(|end| end > now).unwrap_or(true))
        .collect())
}

/// The next `limit` timed events on the device's calendars, soonest first, in the shape of the
/// other calendar sources (`UpcomingCalendarEvent`): `{ summary, start, end, calendar_link,
/// meeting_link, location, attendees }`. Empty when unsupported, switched off or not permitted.
#[tauri::command]
pub async fn eventkit_upcoming_events<R: Runtime>(app: AppHandle<R>, limit: Option<usize>) -> Result<Vec<Value>, String> {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        return Ok(upcoming(&app, limit.unwrap_or(3))
            .await?
            .into_iter()
            .map(|e| {
                json!({
                    "summary": e.summary,
                    "start": e.start,
                    "end": e.end,
                    "calendar_link": Value::Null,
                    "meeting_link": e.meeting_link,
                    "location": e.location,
                    "attendees": e.attendees,
                })
            })
            .collect());
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        let _ = (app, limit);
        Ok(Vec::new())
    }
}

/// Hands the iOS background reminder refresh (`BGAppRefreshTask`, no webview) what it needs: the
/// lead time, on/off, the category ids and copy, and which pending reminder ids came from which
/// source. The webview calls it every time it (re)schedules reminders (`lib/calendarReminders.ts`).
/// Also asks iOS for the next background run. A no-op off iOS.
#[tauri::command]
pub async fn eventkit_set_reminder_config<R: Runtime>(app: AppHandle<R>, config: Value) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_eventkit::EventKitExt;
        let json = serde_json::to_string(&config).map_err(|e| e.to_string())?;
        return tauri::async_runtime::spawn_blocking(move || app.eventkit().set_reminder_config(json))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = (app, config);
        Ok(())
    }
}
