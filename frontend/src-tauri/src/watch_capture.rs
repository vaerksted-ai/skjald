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

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime, State};

use crate::database::repositories::recording_extras::{ConsentParticipant, ConsentRecord};
use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

/// Event name the webview listens for once a watch recording is a session.
pub const IMPORTED_EVENT: &str = "watch-session-imported";
/// The watch asks the phone to show the participant card (strict jurisdictions).
pub const CONSENT_REQUESTED_EVENT: &str = "watch-consent-requested";
pub const CONSENT_CANCELLED_EVENT: &str = "watch-consent-cancelled";
/// "Open on iPhone" was tapped on the watch while the app is running.
pub const OPEN_SESSION_EVENT: &str = "watch-open-session";

// The Tauri-free half (settings, status, consent record, markers, cards, the next meeting, and
// the import-then-acknowledge ordering) lives in `skjald_core::watch`, shared with the SwiftUI app.
pub use skjald_core::watch::*;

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
    let next = next_meeting();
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
    if next_meeting.is_some() {
        skjald_core::watch::set_next_meeting(next_meeting);
    } else if clear_next_meeting == Some(true) {
        skjald_core::watch::set_next_meeting(None);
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
