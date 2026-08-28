//! Wires the `session-transition` Tauri event stream (T2 StateStore) into
//! PostHog. Three events, minimum surface, arch spec §5:
//!
//! | Event                        | Fired at                    | Payload                                            |
//! |------------------------------|-----------------------------|----------------------------------------------------|
//! | `session_intended`           | ∅ → intended                | `{ meetingId, intent_source, intent_at }`          |
//! | `session_capturing_started`  | intended → capturing        | `{ meetingId, latencyMs, intent_source }`          |
//! | `session_terminal`           | any → terminal              | `{ meetingId, terminalState, failure_reason?, durationMs, intent_source }` |
//!
//! Do NOT extend with per-frame stats, state-duration breakdowns, or model
//! warmup timers — shape spec rabbit-hole "observability creep" applies.
//! Consent is respected via `AnalyticsClient` internals: if the singleton
//! isn't initialised (consent off), tracks are no-ops.

use crate::analytics::commands::analytics_client;
use crate::database::repositories::state_store::SessionTransitionEvent;
use crate::database::repositories::{
    meeting::MeetingsRepository, state_store::read_meeting_snapshot,
};
use chrono::DateTime;
use sqlx::SqlitePool;
use std::collections::HashMap;
use tauri::{AppHandle, Listener, Runtime};
use tracing::warn;

const TERMINAL_STATES: &[&str] = &["saved", "failed", "stopped"];

/// Subscribes to `session-transition` on the given AppHandle and forwards each
/// transition to PostHog. Runs a single listener task for the process — call
/// once from setup.
pub fn spawn_observer<R: Runtime>(app: AppHandle<R>, pool: SqlitePool) {
    let app_for_handler = app.clone();
    app.listen("session-transition", move |event| {
        let payload = event.payload().to_string();
        let app_h = app_for_handler.clone();
        let pool_h = pool.clone();
        tauri::async_runtime::spawn(async move {
            match serde_json::from_str::<SessionTransitionEvent>(&payload) {
                Ok(ev) => handle_transition(&app_h, &pool_h, ev).await,
                Err(e) => warn!(
                    "session-transition analytics observer: failed to parse payload ({e}); raw={payload}"
                ),
            }
        });
    });
}

async fn handle_transition<R: Runtime>(
    _app: &AppHandle<R>,
    pool: &SqlitePool,
    event: SessionTransitionEvent,
) {
    let client = match analytics_client() {
        Some(c) => c,
        None => return, // consent off / init not yet run — no-op
    };

    match event.state.as_str() {
        "intended" => {
            let mut props = HashMap::new();
            props.insert("meeting_id".into(), event.meeting_id.clone());
            if let Some(src) = event.intent_source.clone() {
                props.insert("intent_source".into(), src);
            }
            props.insert("intent_at".into(), event.timestamp.clone());
            let _ = client.track_event("session_intended", Some(props)).await;
        }
        "capturing" => {
            let mut props = HashMap::new();
            props.insert("meeting_id".into(), event.meeting_id.clone());
            if let Ok(Some(m)) = read_meeting_snapshot(pool, &event.meeting_id).await {
                if let Some(src) = &m.intent_source {
                    props.insert("intent_source".into(), src.clone());
                }
                // latencyMs computed from intent_at → started_at per arch spec §5.
                if let (Some(intent), Some(started)) = (&m.intent_at, &m.started_at) {
                    if let Some(ms) = elapsed_ms(intent, started) {
                        props.insert("latencyMs".into(), ms.to_string());
                    }
                }
            }
            let _ = client
                .track_event("session_capturing_started", Some(props))
                .await;
        }
        state if TERMINAL_STATES.contains(&state) => {
            let mut props = HashMap::new();
            props.insert("meeting_id".into(), event.meeting_id.clone());
            props.insert("terminalState".into(), state.to_string());
            if let Some(reason) = event.failure_reason.clone() {
                props.insert("failure_reason".into(), reason);
            }
            if let Ok(Some(m)) =
                MeetingsRepository::get_meeting_metadata(pool, &event.meeting_id).await
            {
                if let Some(src) = &m.intent_source {
                    props.insert("intent_source".into(), src.clone());
                }
                if let (Some(start), Some(end)) = (&m.started_at, &m.ended_at) {
                    if let Some(ms) = elapsed_ms(start, end) {
                        props.insert("durationMs".into(), ms.to_string());
                    }
                }
            }
            let _ = client.track_event("session_terminal", Some(props)).await;
        }
        // `finalizing` produces no analytics event by design — the funnel
        // Magnus's ship-bar reads is `intended → capturing_started → terminal`.
        _ => {}
    }
}

fn elapsed_ms(from_rfc3339: &str, to_rfc3339: &str) -> Option<i64> {
    let from = DateTime::parse_from_rfc3339(from_rfc3339).ok()?;
    let to = DateTime::parse_from_rfc3339(to_rfc3339).ok()?;
    Some((to - from).num_milliseconds().max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_ms_returns_positive_delta() {
        let a = "2026-08-01T10:00:00Z";
        let b = "2026-08-01T10:00:01.250Z";
        assert_eq!(elapsed_ms(a, b), Some(1250));
    }

    #[test]
    fn elapsed_ms_clamps_negatives_to_zero() {
        // Wall clock skew: end before start. Real usage shouldn't produce
        // this, but if it does, don't emit a negative latency to PostHog.
        let a = "2026-08-01T10:00:01Z";
        let b = "2026-08-01T10:00:00Z";
        assert_eq!(elapsed_ms(a, b), Some(0));
    }

    #[test]
    fn elapsed_ms_none_on_unparseable() {
        assert_eq!(elapsed_ms("nope", "2026-08-01T10:00:00Z"), None);
        assert_eq!(elapsed_ms("2026-08-01T10:00:00Z", "nope"), None);
    }

    #[test]
    fn terminal_states_covers_arch_spec_definition() {
        // Guards against silent drift — arch spec §1 terminals are saved / failed / stopped.
        assert_eq!(TERMINAL_STATES, &["saved", "failed", "stopped"]);
    }

    // Payload-shape assertions per event: build the props map the observer
    // would send for a given transition and verify keys+values. This is what
    // keeps the PostHog query in the bet's metadata.posthog_query readable
    // (session_intended, session_capturing_started, session_terminal).

    fn base_intended_event() -> SessionTransitionEvent {
        SessionTransitionEvent {
            meeting_id: "m1".into(),
            state: "intended".into(),
            intent_source: Some("ios-notification".into()),
            failure_reason: None,
            finalizing_stage: None,
            timestamp: "2026-08-01T10:00:00Z".into(),
        }
    }

    #[test]
    fn intended_payload_contains_intent_source_and_intent_at() {
        // We can't instantiate a real AnalyticsClient in-process here without
        // network; instead we inline the property build to match the observer.
        let ev = base_intended_event();
        let mut props = HashMap::new();
        props.insert("meeting_id".into(), ev.meeting_id.clone());
        if let Some(src) = ev.intent_source.clone() {
            props.insert("intent_source".into(), src);
        }
        props.insert("intent_at".into(), ev.timestamp.clone());

        assert_eq!(props.get("meeting_id").map(String::as_str), Some("m1"));
        assert_eq!(
            props.get("intent_source").map(String::as_str),
            Some("ios-notification")
        );
        assert_eq!(
            props.get("intent_at").map(String::as_str),
            Some("2026-08-01T10:00:00Z")
        );
    }
}
