//! Apple Calendar through EventKit (iOS): the calendars already on the device, read-only, with no
//! sign-in. `tauri-plugin-eventkit` does the reading; these commands wrap it for the webview and
//! keep one preference, whether Skjald uses the device's calendars at all.
//!
//! iOS cannot revoke a permission from inside an app, so "Disconnect" only turns the use off
//! here; the person turns the permission itself off in iOS Settings.
//!
//! Every command exists on every platform so the frontend can call it unconditionally: off iOS
//! `eventkit_status` says `{ supported: false }` and the event list is empty.

use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};

const ENABLED_KEY: &str = "apple_calendar_enabled";
/// How far ahead Home, reminders and the watch look, as the Google and Outlook sources do.
#[cfg(target_os = "ios")]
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
    #[cfg(not(target_os = "ios"))]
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
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(json!({ "supported": false }))
    }
}

/// Stops using the device's calendars. The permission stays; iOS Settings is where it goes.
#[tauri::command]
pub async fn eventkit_disconnect<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    set_enabled(&app, false)
}

/// The next `limit` timed events on the device's calendars, soonest first, in the shape of the
/// other calendar sources (`UpcomingCalendarEvent`): `{ summary, start, end, calendar_link,
/// meeting_link, location, attendees }`. Empty when unsupported, switched off or not permitted.
#[tauri::command]
pub async fn eventkit_upcoming_events<R: Runtime>(app: AppHandle<R>, limit: Option<usize>) -> Result<Vec<Value>, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_eventkit::EventKitExt;
        if !enabled(&app) {
            return Ok(Vec::new());
        }
        let now = chrono::Utc::now();
        let from_ms = now.timestamp_millis();
        let to_ms = (now + chrono::Duration::days(WINDOW_DAYS)).timestamp_millis();
        let limit = limit.unwrap_or(3).min(200) as u32;
        let events = tauri::async_runtime::spawn_blocking(move || app.eventkit().events(from_ms, to_ms, limit))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return Ok(events
            .events
            .into_iter()
            // Skip what is already over (an event that started earlier today and ended).
            .filter(|e| chrono::DateTime::parse_from_rfc3339(&e.end).map(|end| end > now).unwrap_or(true))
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
    #[cfg(not(target_os = "ios"))]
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
