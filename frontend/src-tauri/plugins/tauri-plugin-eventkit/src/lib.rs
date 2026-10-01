//! In-house, iOS-only Tauri plugin: read-only EventKit. Compiled in only as an iOS-target
//! dependency of the app crate, like `tauri-plugin-storekit`.
//!
//! Commands are called from the app's Rust code (`run_mobile_plugin`), never from the webview,
//! so there is no capability entry to maintain.
//! - `status`: the calendar permission, without asking.
//! - `request_access`: raises the system prompt once (iOS 17's full access, or the legacy
//!   request before it) and answers the new status. Blocks until the person answers.
//! - `events`: upcoming timed events from every calendar on the device, soonest first.
//! - `calendars`: every event calendar on the device (id, title, account, kind).
//! - `set_reminder_config`: stores the reminder settings for the native background refresh
//!   (`BackgroundReminderRefresh.swift`, a `BGAppRefreshTask` that runs without the webview) and
//!   asks iOS for its next run.
//! - `take_pending_reminder_action`: the meeting reminder's Record tap that launched the app,
//!   kept by the vendored notification plugin because no webview listener existed yet.
//!
//! Skjald only ever reads: it never creates, changes or deletes an event.

use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{mobile::PluginInvokeError, Builder, PluginHandle, TauriPlugin},
    Manager, Runtime,
};

tauri::ios_plugin_binding!(init_plugin_eventkit);

pub struct EventKit<R: Runtime>(PluginHandle<R>);

/// `state`: `not_determined` | `authorized` (full access) | `write_only` (iOS 17: cannot read) |
/// `denied` | `restricted`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Status {
    pub state: String,
}

/// One event, in the shape the other calendar sources use. Times are ISO 8601, UTC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub summary: String,
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub location: Option<String>,
    /// A Zoom, Meet, Teams or Webex link found in the event's link, location or notes.
    #[serde(default)]
    pub meeting_link: Option<String>,
    /// The other attendees' names; the person themself is left out.
    #[serde(default)]
    pub attendees: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Events {
    pub events: Vec<Event>,
}

/// One calendar. `kind`: `local` | `caldav` | `exchange` | `subscription` | `birthday`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source_title: String,
    pub kind: String,
    #[serde(default)]
    pub allows_writes: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Calendars {
    pub calendars: Vec<Calendar>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EventsArgs {
    /// Window start and end, milliseconds since the epoch.
    from_ms: i64,
    to_ms: i64,
    limit: u32,
    /// The person's explicit calendar choices (calendar id -> on/off).
    overrides: std::collections::HashMap<String, bool>,
}

#[derive(Serialize)]
struct ReminderConfigArgs {
    /// The webview's reminder store payload as JSON text, kept verbatim in `UserDefaults`.
    json: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Acknowledged {
    #[allow(dead_code)]
    ok: bool,
}

impl<R: Runtime> EventKit<R> {
    pub fn status(&self) -> Result<Status, PluginInvokeError> {
        self.0.run_mobile_plugin::<Status>("status", ())
    }

    pub fn request_access(&self) -> Result<Status, PluginInvokeError> {
        self.0.run_mobile_plugin::<Status>("requestAccess", ())
    }

    pub fn events(
        &self,
        from_ms: i64,
        to_ms: i64,
        limit: u32,
        overrides: std::collections::HashMap<String, bool>,
    ) -> Result<Events, PluginInvokeError> {
        self.0.run_mobile_plugin::<Events>("events", EventsArgs { from_ms, to_ms, limit, overrides })
    }

    pub fn calendars(&self) -> Result<Calendars, PluginInvokeError> {
        self.0.run_mobile_plugin::<Calendars>("calendars", ())
    }

    pub fn set_reminder_config(&self, json: String) -> Result<(), PluginInvokeError> {
        self.0.run_mobile_plugin::<Acknowledged>("setReminderConfig", ReminderConfigArgs { json }).map(|_| ())
    }

    /// The meeting-reminder Record the person last tapped (`{ actionId, extra, at }`), handed over
    /// once; `None` when there is none. See `takePendingReminderAction` in `EventKitPlugin.swift`.
    pub fn take_pending_reminder_action(&self) -> Result<Option<serde_json::Value>, PluginInvokeError> {
        let reply = self.0.run_mobile_plugin::<serde_json::Value>("takePendingReminderAction", ())?;
        Ok(reply.get("action").filter(|a| !a.is_null()).cloned())
    }
}

pub trait EventKitExt<R: Runtime> {
    fn eventkit(&self) -> &EventKit<R>;
}

impl<R: Runtime, T: Manager<R>> EventKitExt<R> for T {
    fn eventkit(&self) -> &EventKit<R> {
        self.state::<EventKit<R>>().inner()
    }
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("eventkit")
        .setup(|app, api| {
            let handle = api.register_ios_plugin(init_plugin_eventkit)?;
            app.manage(EventKit(handle));
            Ok(())
        })
        .build()
}
