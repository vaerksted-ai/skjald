//! Apple Watch capture: the phone's end.
//!
//! The watch app records and queues audio and never transcribes (see `design_handoff_skjald_v5`
//! README §7). `tauri-plugin-watch-capture` receives each file over WatchConnectivity; a
//! dedicated thread long-polls it, imports the file through the ordinary import pipeline,
//! tags the session `source = 'watch'`, stores the markers the wearer dropped, and only then
//! acknowledges the recording so the watch may delete its copy. A failure before the
//! acknowledgement leaves the file in the inbox, and the plugin offers it again on the next
//! launch. Everything is a no-op off iOS.
//!
//! The phone also talks to the watch about four other things (all over the same plugin):
//!
//! * **Settings the watch needs** (`push_context`): whether to announce, whether the region's
//!   rule is strict, the announcement line, "Show on Apple Watch", "Upload from the watch",
//!   where processing really happens, and the next meeting. The watch decides by itself where
//!   a recording goes (send now / upload / queue); see `SkjaldWatch/Routing.swift`.
//! * **The participant card** (strict jurisdictions): the watch asks, this module raises
//!   `watch-consent-requested`, the webview shows its participant card and answers with
//!   `watch_consent_progress` ("n of m agreed"). The watch starts when everyone has.
//! * **Write-up finished**: on `outcome-written` for a watch session the watch is told, and
//!   shows "Ready on iPhone".
//! * **Status** for Settings > Apple Watch (`watch_status`, `get/set_watch_settings`).

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime, State};

use crate::database::repositories::recording_extras::{ConsentParticipant, ConsentRecord, Marker, RecordingExtras};
use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

/// Event name the webview listens for once a watch recording is a session.
pub const IMPORTED_EVENT: &str = "watch-session-imported";
/// The watch asks the phone to show the participant card (strict jurisdictions).
pub const CONSENT_REQUESTED_EVENT: &str = "watch-consent-requested";
pub const CONSENT_CANCELLED_EVENT: &str = "watch-consent-cancelled";
/// "Open on iPhone" was tapped on the watch while the app is running.
pub const OPEN_SESSION_EVENT: &str = "watch-open-session";

/// The value of `meetings.source` for a session that came from the watch.
pub use skjald_core::timeline::SOURCE_WATCH;

/// Settings > Apple Watch > "Upload from the watch": with Process on Cloud, a watch with Wi-Fi
/// or cellular uploads without the phone. Off by default.
pub const UPLOAD_KEY: &str = "watch.upload_from_watch";
/// Settings > Apple Watch > "Meeting reminders" (Show on Apple Watch). On by default.
pub const REMINDERS_KEY: &str = "watch.show_reminders";
/// The announcement line the watch shows ("Tell the room"), as the webview last wrote it.
pub const ANNOUNCE_LINE_KEY: &str = "watch.announce_line";
/// Said when the webview has not supplied the region's line yet.
pub const DEFAULT_ANNOUNCE_LINE: &str = "I am recording this meeting with Skjald.";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchImported {
    pub meeting_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettings {
    pub upload_from_watch: bool,
    pub show_reminders: bool,
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self { upload_from_watch: false, show_reminders: true }
    }
}

/// `true`/`false` as stored; anything else (or nothing) is `default`.
pub fn parse_flag(stored: Option<&str>, default: bool) -> bool {
    match stored.map(str::trim) {
        Some("true") | Some("1") | Some("on") => true,
        Some("false") | Some("0") | Some("off") => false,
        _ => default,
    }
}

pub async fn load_settings(pool: &sqlx::SqlitePool) -> WatchSettings {
    let d = WatchSettings::default();
    WatchSettings {
        upload_from_watch: parse_flag(get_setting(pool, UPLOAD_KEY).await.as_deref(), d.upload_from_watch),
        show_reminders: parse_flag(get_setting(pool, REMINDERS_KEY).await.as_deref(), d.show_reminders),
    }
}

/// What Settings > Apple Watch > Status shows.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WatchStatusReport {
    /// False off iOS, or where WatchConnectivity is unavailable: the section stays hidden.
    pub supported: bool,
    pub paired: bool,
    /// The Skjald watch app is installed on the paired watch.
    pub installed: bool,
    /// The watch app is running and in range right now.
    pub reachable: bool,
    /// Recordings waiting to be sent: on the watch (as it last said) plus received here and
    /// not yet imported.
    pub queue_count: u32,
    /// Bytes of the recordings still on the watch.
    pub queue_bytes: u64,
}

impl WatchStatusReport {
    /// The section is worth showing: a watch is paired (design: "shown only when paired").
    pub fn visible(&self) -> bool {
        self.supported && self.paired
    }
}

/// The consent record of a watch recording: what the wearer said or confirmed on the wrist,
/// and (strict jurisdictions) who agreed on the phone. `None` when the watch did not announce
/// (Announce off and a standard region), which reads like an import.
pub fn build_consent(
    announced_at_ms: f64,
    region: &str,
    language: &str,
    strict: bool,
    wording: &str,
    participants: Vec<ConsentParticipant>,
) -> Option<ConsentRecord> {
    use chrono::{TimeZone, Utc};
    if !(announced_at_ms.is_finite() && announced_at_ms > 0.0) {
        return None;
    }
    let at = Utc.timestamp_millis_opt(announced_at_ms as i64).single()?;
    Some(ConsentRecord {
        announced_at: at.to_rfc3339(),
        region: region.to_string(),
        language: language.to_string(),
        wording: wording.to_string(),
        strict,
        participants,
    })
}

/// The extras a watch recording carries: its markers (the consent record is added by the
/// importer, which knows what was agreed).
pub fn extras_for_markers(markers_seconds: &[f64], duration_seconds: f64) -> RecordingExtras {
    let mut markers: Vec<Marker> = markers_seconds
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t >= 0.0 && (duration_seconds <= 0.0 || *t <= duration_seconds))
        .map(|t| Marker { t })
        .collect();
    markers.sort_by(|a, b| a.t.total_cmp(&b.t));
    RecordingExtras { markers, ..Default::default() }
}

/// "Watch recording, 30 Sep 14:05": what the session is called until it has a better name.
pub fn default_title(started_at_ms: f64) -> String {
    use chrono::{Local, TimeZone};
    let when = if started_at_ms > 0.0 {
        Local.timestamp_millis_opt(started_at_ms as i64).single()
    } else {
        None
    }
    .unwrap_or_else(Local::now);
    format!("Watch recording, {}", when.format("%-d %b %H:%M"))
}

/// "2 of 3 agreed" as numbers. Nobody on the card is "0 of 0", which the watch never starts on.
pub fn consent_tally(people: &[ConsentParticipant]) -> (u32, u32) {
    (people.iter().filter(|p| p.agreed).count() as u32, people.len() as u32)
}

// --- Participant cards and the next meeting (process-wide, in memory) -----------------------

/// A participant card the webview has shown for the watch, by the watch's request id: kept so
/// the consent record of the recording that follows can name who agreed.
struct Card {
    participants: Vec<ConsentParticipant>,
    wording: String,
}

static CARDS: Mutex<Option<HashMap<String, Card>>> = Mutex::new(None);

fn remember_card(request_id: &str, card: Card) {
    let mut guard = CARDS.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 32 {
        map.clear(); // cards that never led to a recording; bounded, not precious
    }
    map.insert(request_id.to_string(), card);
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn card_for(request_id: &str) -> Option<(Vec<ConsentParticipant>, String)> {
    let guard = CARDS.lock().unwrap_or_else(|p| p.into_inner());
    guard.as_ref()?.get(request_id).map(|c| (c.participants.clone(), c.wording.clone()))
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
fn forget_card(request_id: &str) {
    if let Some(map) = CARDS.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        map.remove(request_id);
    }
}

/// The next meeting, as the webview (which reads the calendars) last reported it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NextMeeting {
    pub title: String,
    pub start_ms: f64,
    #[serde(default)]
    pub place: String,
}

#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
static NEXT_MEETING: Mutex<Option<NextMeeting>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
struct ConsentRequested {
    request_id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
struct OpenSession {
    meeting_id: String,
}

// --- iOS: the event relay and what it does ---------------------------------------------------

#[cfg(target_os = "ios")]
pub fn start_event_relay<R: Runtime>(app: &AppHandle<R>) {
    use tauri::{Emitter, Listener};
    use tauri_plugin_watch_capture::WatchCaptureExt;

    // Write-up finished -> "Ready on iPhone" on the watch, for watch sessions.
    {
        let for_handler = app.clone();
        app.listen(crate::record_flow::events::OUTCOME_WRITTEN, move |event| {
            let Some(meeting_id) = serde_json::from_str::<serde_json::Value>(event.payload())
                .ok()
                .and_then(|v| v.get("meetingId").and_then(|m| m.as_str().map(str::to_string)))
            else {
                return;
            };
            let app = for_handler.clone();
            tauri::async_runtime::spawn(async move { notify_outcome_ready(app, meeting_id).await });
        });
    }

    let app = app.clone();
    // The watch may already be waiting for our settings.
    {
        let app = app.clone();
        tauri::async_runtime::spawn(async move { push_context(&app).await });
    }
    std::thread::Builder::new()
        .name("watch-capture-events".into())
        .spawn(move || loop {
            match app.watch_capture().next_event() {
                Ok(event) => match event.kind.as_str() {
                    "file_received" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move { import_received(app, event).await });
                    }
                    "consent_requested" => {
                        let _ = app.emit(CONSENT_REQUESTED_EVENT, &ConsentRequested { request_id: event.request_id });
                    }
                    "consent_cancelled" => {
                        let _ = app.emit(CONSENT_CANCELLED_EVENT, &ConsentRequested { request_id: event.request_id });
                    }
                    "open_session" => {
                        let _ = app.emit(OPEN_SESSION_EVENT, &OpenSession { meeting_id: event.meeting_id });
                    }
                    "state_changed" => {
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move { push_context(&app).await });
                    }
                    other => log::warn!("watch-capture: unknown event {:?}", other),
                },
                Err(e) => {
                    log::error!("watch-capture: nextEvent failed: {}", e);
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            }
        })
        .expect("spawn watch-capture event thread");
}

#[cfg(not(target_os = "ios"))]
pub fn start_event_relay<R: Runtime>(_app: &AppHandle<R>) {}

/// The session already made from this watch recording, if any.
pub async fn meeting_for_watch_id(pool: &sqlx::SqlitePool, watch_id: &str) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT id FROM meetings WHERE watch_id = ?")
        .bind(watch_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// Imports one received recording, at most once, and acknowledges it only when everything
/// that belongs to it is stored.
///
/// The watch's id is written with the meeting (unique, same transaction), so a repeat of the
/// same recording - a retried transfer, or the app dying before the acknowledgement - finds
/// its session and skips the import. Every step after the import is idempotent and runs again
/// on a repeat: storing the markers and the consent record, then acknowledging. If any step
/// fails the recording is not acknowledged and stays in the phone's inbox, offered again at
/// the next launch.
#[cfg(target_os = "ios")]
async fn import_received<R: Runtime>(app: AppHandle<R>, event: tauri_plugin_watch_capture::WatchEvent) {
    use std::time::Duration;
    use tauri::{Emitter, Manager};
    use tauri_plugin_watch_capture::WatchCaptureExt;

    use crate::audio::import::{is_import_in_progress, start_import, ImportOrigin};
    use crate::database::repositories::recording_extras::RecordingExtrasRepository;

    /// Recordings are handled one at a time, so two arriving together cannot race for the
    /// import slot or both pass the duplicate check.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _turn = ONE_AT_A_TIME.lock().await;

    let Some(state) = app.try_state::<crate::state::AppState>() else {
        log::error!("watch-capture: app state missing for {}", event.id);
        return;
    };
    let pool = state.db_manager.pool();

    let meeting_id = match meeting_for_watch_id(pool, &event.id).await {
        Some(id) => id,
        None => {
            let title = default_title(event.started_at_ms);
            let origin = ImportOrigin { source: SOURCE_WATCH, watch_id: Some(event.id.clone()) };
            let mut delays = [30u64, 120, 600].into_iter();
            loop {
                // Another import (from the Import page) holds the slot: wait for it.
                let mut waited = 0;
                while is_import_in_progress() && waited < 360 {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    waited += 1;
                }
                match start_import(app.clone(), event.path.clone(), title.clone(), None, None, None, None, Some(origin.clone())).await {
                    Ok(done) => break done.meeting_id,
                    Err(e) => match delays.next() {
                        Some(delay) => {
                            log::warn!("watch-capture: import of {} failed ({}); retrying in {}s", event.id, e, delay);
                            tokio::time::sleep(Duration::from_secs(delay)).await;
                        }
                        None => {
                            // Not acknowledged: the file stays in the inbox for the next launch.
                            log::error!("watch-capture: import of {} failed: {}", event.id, e);
                            return;
                        }
                    },
                }
            }
        }
    };

    let mut extras = extras_for_markers(&event.markers_seconds, event.duration_seconds);
    extras.consent = consent_for_event(pool, &event).await;
    if !extras.markers.is_empty() || extras.consent.is_some() {
        if let Err(e) = RecordingExtrasRepository::save(pool, &meeting_id, &extras).await {
            log::error!("watch-capture: could not store markers for {}: {}", meeting_id, e);
            return;
        }
    }

    if let Err(e) = app.watch_capture().acknowledge(event.id.clone()) {
        log::error!("watch-capture: could not acknowledge {}: {}", event.id, e);
        return;
    }
    if !event.consent_request_id.is_empty() {
        forget_card(&event.consent_request_id);
    }
    let _ = app.emit(IMPORTED_EVENT, &WatchImported { meeting_id });
}

/// What was announced and agreed before this recording started on the wrist.
#[cfg(target_os = "ios")]
async fn consent_for_event(pool: &sqlx::SqlitePool, event: &tauri_plugin_watch_capture::WatchEvent) -> Option<ConsentRecord> {
    if event.announced_at_ms <= 0.0 {
        return None;
    }
    let settings = crate::consent::load_settings(pool).await;
    let card = card_for(&event.consent_request_id);
    let wording = if !event.announce_line.is_empty() {
        event.announce_line.clone()
    } else {
        card.as_ref().map(|c| c.1.clone()).unwrap_or_default()
    };
    let participants = card.map(|c| c.0).unwrap_or_default();
    build_consent(event.announced_at_ms, &settings.region, &settings.language, settings.strict, &wording, participants)
}

/// Tells the watch a watch session's write-up is done. Not a watch session: nothing to do.
#[cfg(target_os = "ios")]
async fn notify_outcome_ready<R: Runtime>(app: AppHandle<R>, meeting_id: String) {
    use tauri::Manager;
    use tauri_plugin_watch_capture::WatchCaptureExt;

    let Some(state) = app.try_state::<AppState>() else { return };
    let row: Option<(Option<String>, String)> = sqlx::query_as("SELECT watch_id, title FROM meetings WHERE id = ?")
        .bind(&meeting_id)
        .fetch_optional(state.db_manager.pool())
        .await
        .ok()
        .flatten();
    if let Some((Some(watch_id), title)) = row {
        if let Err(e) = app.watch_capture().notify_outcome_ready(watch_id, meeting_id, title) {
            log::warn!("watch-capture: could not tell the watch: {}", e);
        }
    }
}

/// Sends the watch what it needs to decide without asking: the announce/strict rule, the
/// line, the switches, where processing really happens and the next meeting.
#[cfg(target_os = "ios")]
pub async fn push_context<R: Runtime>(app: &AppHandle<R>) {
    use tauri::Manager;
    use tauri_plugin_watch_capture::{WatchCaptureExt, WatchContext};

    let Some(state) = app.try_state::<AppState>() else { return };
    let pool = state.db_manager.pool();
    let settings = load_settings(pool).await;
    let consent = crate::consent::load_settings(pool).await;
    let next = NEXT_MEETING.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let line = get_setting(pool, ANNOUNCE_LINE_KEY)
        .await
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ANNOUNCE_LINE.to_string());
    let context = WatchContext {
        announce: Some(crate::consent::load_announce(pool).await),
        strict: Some(consent.strict),
        announce_line: Some(line),
        show_reminders: Some(settings.show_reminders),
        upload_from_watch: Some(settings.upload_from_watch),
        process_on: Some(crate::cloud_processing::effective(pool).await.as_str().to_string()),
        next_title: Some(next.as_ref().map(|n| n.title.clone()).unwrap_or_default()),
        next_start_ms: next.as_ref().map(|n| n.start_ms),
        next_place: next.map(|n| n.place),
    };
    let app = app.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = app.watch_capture().set_context(&context) {
            log::warn!("watch-capture: could not send settings to the watch: {}", e);
        }
    })
    .await;
}

#[cfg(not(target_os = "ios"))]
pub async fn push_context<R: Runtime>(_app: &AppHandle<R>) {}

// --- Commands (Settings > Apple Watch, and the webview's half of the consent card) ----------

/// Paired, installed, reachable and how much is queued. The Settings row is shown only when
/// `paired` (see `WatchStatusReport::visible`). Off iOS: all false.
#[tauri::command]
pub async fn watch_status<R: Runtime>(app: AppHandle<R>) -> Result<WatchStatusReport, String> {
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_watch_capture::WatchCaptureExt;
        let handle = app.clone();
        let status = tauri::async_runtime::spawn_blocking(move || handle.watch_capture().status())
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        return Ok(WatchStatusReport {
            supported: status.supported,
            paired: status.paired,
            installed: status.installed,
            reachable: status.reachable,
            queue_count: status.watch_queue_count + status.pending_count,
            queue_bytes: status.watch_queue_bytes,
        });
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = app;
        Ok(WatchStatusReport::default())
    }
}

#[tauri::command]
pub async fn get_watch_settings(state: State<'_, AppState>) -> Result<WatchSettings, String> {
    Ok(load_settings(state.db_manager.pool()).await)
}

/// Saves the two switches and sends them to the watch at once.
#[tauri::command]
pub async fn set_watch_settings<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    settings: WatchSettings,
) -> Result<WatchSettings, String> {
    let pool = state.db_manager.pool();
    set_setting(pool, UPLOAD_KEY, if settings.upload_from_watch { "true" } else { "false" })
        .await
        .map_err(|e| format!("Failed to save Upload from the watch: {e}"))?;
    set_setting(pool, REMINDERS_KEY, if settings.show_reminders { "true" } else { "false" })
        .await
        .map_err(|e| format!("Failed to save Meeting reminders on the watch: {e}"))?;
    push_context(&app).await;
    Ok(load_settings(pool).await)
}

/// The webview reads what only it knows (the announcement wording for the region, the next
/// calendar event) and passes it on; the watch gets it with the rest of its settings.
/// `clear_next_meeting: true` with no `next_meeting` clears the complication's meeting.
#[tauri::command]
pub async fn watch_sync_state<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    announce_line: Option<String>,
    next_meeting: Option<NextMeeting>,
    clear_next_meeting: Option<bool>,
) -> Result<(), String> {
    if let Some(line) = announce_line.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        set_setting(state.db_manager.pool(), ANNOUNCE_LINE_KEY, line).await.map_err(|e| e.to_string())?;
    }
    {
        let mut next = NEXT_MEETING.lock().unwrap_or_else(|p| p.into_inner());
        if next_meeting.is_some() {
            *next = next_meeting;
        } else if clear_next_meeting == Some(true) {
            *next = None;
        }
    }
    push_context(&app).await;
    Ok(())
}

/// One person on the participant card the watch asked for.
#[derive(Debug, Clone, Deserialize)]
pub struct CardPerson {
    pub name: String,
    pub agreed: bool,
}

/// The participant card's state, for the watch's "n of m agreed". Called each time someone taps
/// their name; also stores the list so the recording's consent record can name them.
#[tauri::command]
pub async fn watch_consent_progress<R: Runtime>(
    app: AppHandle<R>,
    request_id: String,
    participants: Vec<CardPerson>,
    wording: Option<String>,
) -> Result<(), String> {
    let people: Vec<ConsentParticipant> =
        participants.into_iter().map(|p| ConsentParticipant { name: p.name, agreed: p.agreed }).collect();
    let (agreed, total) = consent_tally(&people);
    remember_card(&request_id, Card { participants: people, wording: wording.unwrap_or_default() });
    #[cfg(target_os = "ios")]
    {
        use tauri_plugin_watch_capture::WatchCaptureExt;
        let handle = app.clone();
        tauri::async_runtime::spawn_blocking(move || handle.watch_capture().consent_progress(request_id, agreed, total))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "ios"))]
    let _ = (app, agreed, total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_sorted_and_clamped_to_the_recording() {
        let extras = extras_for_markers(&[30.0, -1.0, f64::NAN, 5.0, 999.0], 60.0);
        let times: Vec<f64> = extras.markers.iter().map(|m| m.t).collect();
        assert_eq!(times, vec![5.0, 30.0]);
        assert!(extras.consent.is_none());
    }

    #[test]
    fn an_unknown_duration_keeps_every_valid_marker() {
        let extras = extras_for_markers(&[400.0, 1.0], 0.0);
        assert_eq!(extras.markers.len(), 2);
    }

    #[tokio::test]
    async fn the_same_watch_recording_cannot_become_two_sessions() {
        let pool = crate::test_support::test_pool().await;
        let insert = |id: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, source, watch_id) VALUES (?, 't', datetime('now'), datetime('now'), 'watch', 'abc')")
                    .bind(id)
                    .execute(&pool)
                    .await
            }
        };
        assert!(insert("m1").await.is_ok());
        assert!(insert("m2").await.is_err(), "a second session for the same watch id is refused");
        assert_eq!(meeting_for_watch_id(&pool, "abc").await.as_deref(), Some("m1"));
        assert_eq!(meeting_for_watch_id(&pool, "other").await, None);
    }

    #[test]
    fn title_uses_the_start_time() {
        assert!(default_title(1_759_000_000_000.0).starts_with("Watch recording, "));
    }

    #[test]
    fn flags_default_when_unset_or_unreadable() {
        assert!(parse_flag(None, true));
        assert!(!parse_flag(None, false));
        assert!(!parse_flag(Some("false"), true));
        assert!(parse_flag(Some(" true "), false));
        assert!(parse_flag(Some("garbage"), true));
    }

    #[tokio::test]
    async fn watch_settings_default_to_reminders_on_and_upload_off() {
        let pool = crate::test_support::test_pool().await;
        assert_eq!(load_settings(&pool).await, WatchSettings { upload_from_watch: false, show_reminders: true });
        set_setting(&pool, UPLOAD_KEY, "true").await.unwrap();
        set_setting(&pool, REMINDERS_KEY, "false").await.unwrap();
        assert_eq!(load_settings(&pool).await, WatchSettings { upload_from_watch: true, show_reminders: false });
    }

    #[test]
    fn the_watch_section_shows_only_for_a_paired_watch() {
        assert!(!WatchStatusReport::default().visible());
        assert!(!WatchStatusReport { supported: true, paired: false, ..Default::default() }.visible());
        assert!(WatchStatusReport { supported: true, paired: true, ..Default::default() }.visible());
        assert!(!WatchStatusReport { supported: false, paired: true, ..Default::default() }.visible());
    }

    #[test]
    fn the_status_serialises_camel_case_for_the_webview() {
        let json = serde_json::to_value(WatchStatusReport {
            supported: true,
            paired: true,
            installed: true,
            reachable: false,
            queue_count: 2,
            queue_bytes: 10,
        })
        .unwrap();
        assert_eq!(json["queueCount"], 2);
        assert_eq!(json["queueBytes"], 10);
        assert_eq!(json["installed"], true);
    }

    #[test]
    fn a_consent_record_needs_an_announcement_time() {
        assert!(build_consent(0.0, "DK", "da", false, "x", vec![]).is_none());
        assert!(build_consent(f64::NAN, "DK", "da", false, "x", vec![]).is_none());
        let record = build_consent(
            1_759_000_000_000.0,
            "DE",
            "de",
            true,
            "Ich nehme auf.",
            vec![ConsentParticipant { name: "Mette".into(), agreed: true }],
        )
        .unwrap();
        assert!(record.strict);
        assert_eq!(record.region, "DE");
        assert_eq!(record.participants.len(), 1);
        assert!(record.announced_at.starts_with("2025-"));
    }

    #[test]
    fn the_card_tally_counts_who_agreed() {
        let p = |n: &str, a: bool| ConsentParticipant { name: n.into(), agreed: a };
        assert_eq!(consent_tally(&[]), (0, 0));
        assert_eq!(consent_tally(&[p("a", true), p("b", false), p("c", true)]), (2, 3));
    }

    #[test]
    fn a_remembered_card_is_found_until_forgotten() {
        remember_card("req-1", Card { participants: vec![ConsentParticipant { name: "A".into(), agreed: true }], wording: "w".into() });
        assert_eq!(card_for("req-1").map(|c| c.1).as_deref(), Some("w"));
        forget_card("req-1");
        assert!(card_for("req-1").is_none());
    }
}
