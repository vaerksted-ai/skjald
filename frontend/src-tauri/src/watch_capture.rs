//! Apple Watch capture: the phone's end.
//!
//! The watch app records and queues audio and never transcribes (see `design_handoff_skjald_v5`
//! README §7). `tauri-plugin-watch-capture` receives each file over WatchConnectivity; a
//! dedicated thread long-polls it, imports the file through the ordinary import pipeline,
//! tags the session `source = 'watch'`, stores the markers the wearer dropped, and only then
//! acknowledges the recording so the watch may delete its copy. A failure before the
//! acknowledgement leaves the file in the inbox, and the plugin offers it again on the next
//! launch. Everything is a no-op off iOS.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};

use crate::database::repositories::recording_extras::{Marker, RecordingExtras};

/// Event name the webview listens for once a watch recording is a session.
pub const IMPORTED_EVENT: &str = "watch-session-imported";

/// The value of `meetings.source` for a session that came from the watch.
pub const SOURCE_WATCH: &str = "watch";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchImported {
    pub meeting_id: String,
}

/// The extras a watch recording carries: its markers and nothing else. There is no consent
/// record (nobody was asked on the watch); the session reads as having none, like an import.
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

#[cfg(target_os = "ios")]
pub fn start_event_relay<R: Runtime>(app: &AppHandle<R>) {
    use tauri_plugin_watch_capture::WatchCaptureExt;

    let app = app.clone();
    std::thread::Builder::new()
        .name("watch-capture-events".into())
        .spawn(move || loop {
            match app.watch_capture().next_event() {
                Ok(event) if event.kind == "file_received" => {
                    let app = app.clone();
                    tauri::async_runtime::spawn(async move { import_received(app, event).await });
                }
                Ok(event) => log::warn!("watch-capture: unknown event {:?}", event.kind),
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
/// on a repeat: storing the markers, then acknowledging. If any step fails the recording is
/// not acknowledged and stays in the phone's inbox, offered again at the next launch.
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
                match start_import(app.clone(), event.path.clone(), title.clone(), None, None, None, Some(origin.clone())).await {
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

    let extras = extras_for_markers(&event.markers_seconds, event.duration_seconds);
    if !extras.markers.is_empty() {
        if let Err(e) = RecordingExtrasRepository::save(pool, &meeting_id, &extras).await {
            log::error!("watch-capture: could not store markers for {}: {}", meeting_id, e);
            return;
        }
    }

    if let Err(e) = app.watch_capture().acknowledge(event.id.clone()) {
        log::error!("watch-capture: could not acknowledge {}: {}", event.id, e);
        return;
    }
    let _ = app.emit(IMPORTED_EVENT, &WatchImported { meeting_id });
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
}
