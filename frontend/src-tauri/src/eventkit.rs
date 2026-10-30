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

use std::collections::HashMap;

use serde_json::{json, Value};
use tauri::{AppHandle, Runtime};

const ENABLED_KEY: &str = "apple_calendar_enabled";
/// The person's explicit calendar choices, `{ [calendarIdentifier]: true | false }`. A calendar
/// without an entry follows its kind (`calendar_included`), so new calendars default sensibly and
/// an explicit choice always wins.
const OVERRIDES_KEY: &str = "apple_calendar_overrides";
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

/// Whether a calendar counts: the person's choice if they made one, else its kind's default
/// (subscribed and birthday calendars are off). Mirrors `src/lib/appleCalendars.ts` and the Swift
/// `CalendarSelection`.
#[cfg_attr(not(any(target_os = "ios", target_os = "macos", test)), allow(dead_code))]
pub(crate) fn calendar_included(kind: &str, explicit: Option<bool>) -> bool {
    explicit.unwrap_or(kind != "subscription" && kind != "birthday")
}

#[cfg_attr(not(any(target_os = "ios", target_os = "macos")), allow(dead_code))]
fn overrides<R: Runtime>(app: &AppHandle<R>) -> HashMap<String, bool> {
    use tauri_plugin_store::StoreExt;
    app.store("app_preferences.json")
        .ok()
        .and_then(|store| store.get(OVERRIDES_KEY))
        .and_then(|v| v.as_object().cloned())
        .map(|map| map.into_iter().filter_map(|(id, v)| v.as_bool().map(|b| (id, b))).collect())
        .unwrap_or_default()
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

/// Every calendar on the device: `[{ id, title, sourceTitle, kind, allowsWrites, included }]`,
/// `included` being the effective choice. Empty when unsupported or not permitted.
#[tauri::command]
pub async fn eventkit_calendars<R: Runtime>(app: AppHandle<R>) -> Result<Vec<Value>, String> {
    #[cfg(any(target_os = "ios", target_os = "macos"))]
    {
        // (id, title, source title, kind, allows writes)
        #[cfg(target_os = "ios")]
        let found: Vec<(String, String, String, String, bool)> = {
            use tauri_plugin_eventkit::EventKitExt;
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || handle.eventkit().calendars())
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?
                .calendars
                .into_iter()
                .map(|c| (c.id, c.title, c.source_title, c.kind, c.allows_writes))
                .collect()
        };
        #[cfg(target_os = "macos")]
        let found: Vec<(String, String, String, String, bool)> = tauri::async_runtime::spawn_blocking(crate::eventkit_mac::calendars)
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|c| (c.id, c.title, c.source_title, c.kind.to_string(), c.allows_writes))
            .collect();
        let chosen = overrides(&app);
        return Ok(found
            .into_iter()
            .map(|(id, title, source_title, kind, allows_writes)| {
                let included = calendar_included(&kind, chosen.get(&id).copied());
                json!({
                    "id": id,
                    "title": title,
                    "sourceTitle": source_title,
                    "kind": kind,
                    "allowsWrites": allows_writes,
                    "included": included,
                })
            })
            .collect());
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        let _ = app;
        Ok(Vec::new())
    }
}

/// Records the person's explicit choice for one calendar. It always wins over the kind's default.
#[tauri::command]
pub async fn eventkit_set_calendar_included<R: Runtime>(app: AppHandle<R>, id: String, included: bool) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;
    let store = app.store("app_preferences.json").map_err(|e| e.to_string())?;
    let mut map = store.get(OVERRIDES_KEY).and_then(|v| v.as_object().cloned()).unwrap_or_default();
    map.insert(id, Value::Bool(included));
    store.set(OVERRIDES_KEY, Value::Object(map));
    store.save().map_err(|e| e.to_string())
}

/// One upcoming event from the device's calendars, whichever platform read it.
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub struct AppleEvent {
    /// `EKEvent.eventIdentifier`; empty if EventKit gave none.
    pub id: String,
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
    let now = chrono::Utc::now();
    let events = between(app, now.timestamp_millis(), (now + chrono::Duration::days(WINDOW_DAYS)).timestamp_millis(), limit).await?;
    // Skip what is already over (an event that started earlier today and ended).
    Ok(events
        .into_iter()
        .filter(|e| chrono::DateTime::parse_from_rfc3339(&e.end).map(|end| end > now).unwrap_or(true))
        .collect())
}

/// The timed events on the device's calendars overlapping `[from_ms, to_ms]` (Unix milliseconds),
/// past or future, soonest first. Empty when the use is switched off or the permission is not given.
#[cfg(any(target_os = "ios", target_os = "macos"))]
pub async fn between<R: Runtime>(app: &AppHandle<R>, from_ms: i64, to_ms: i64, limit: usize) -> Result<Vec<AppleEvent>, String> {
    if !enabled(app) {
        return Ok(Vec::new());
    }
    let limit = limit.min(200);
    let chosen = overrides(app);

    #[cfg(target_os = "ios")]
    let events: Vec<AppleEvent> = {
        use tauri_plugin_eventkit::EventKitExt;
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || handle.eventkit().events(from_ms, to_ms, limit as u32, chosen))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?
            .events
            .into_iter()
            .map(|e| AppleEvent {
                id: e.id,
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
        tauri::async_runtime::spawn_blocking(move || crate::eventkit_mac::events(from_ms, to_ms, limit, &chosen))
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|e| AppleEvent {
                id: e.id,
                summary: e.summary,
                start: e.start,
                end: e.end,
                meeting_link: e.meeting_link,
                location: e.location,
                attendees: e.attendees,
            })
            .collect();

    Ok(events)
}

/// The next `limit` timed events on the device's calendars, soonest first, in the shape of the
/// other calendar sources (`UpcomingCalendarEvent`): `{ id, source, summary, start, end, calendar_link,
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
                    "id": e.id,
                    "source": "apple",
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

/// The meeting-reminder Record the person last tapped, once: `{ actionId, extra, at }` or null.
/// The webview collects it on launch, when the notification plugin's own event had no listener
/// to reach (`lib/pendingReminderAction.ts`). Null off iOS.
#[tauri::command]
pub async fn eventkit_take_pending_reminder_action<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_eventkit::EventKitExt;
        return tauri::async_runtime::spawn_blocking(move || app.eventkit().take_pending_reminder_action())
            .await
            .map_err(|e| e.to_string())?
            .map(|action| action.unwrap_or(Value::Null))
            .map_err(|e| e.to_string());
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscribed_and_birthday_calendars_are_off_by_default() {
        for kind in ["local", "caldav", "exchange", "something-new"] {
            assert!(calendar_included(kind, None), "{kind}");
        }
        assert!(!calendar_included("subscription", None));
        assert!(!calendar_included("birthday", None));
    }

    #[test]
    fn an_explicit_choice_always_wins() {
        assert!(calendar_included("subscription", Some(true)));
        assert!(calendar_included("birthday", Some(true)));
        assert!(!calendar_included("caldav", Some(false)));
    }
}
