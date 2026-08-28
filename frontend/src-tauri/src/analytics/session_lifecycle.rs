//! Wires the `session-transition` Tauri event stream (T2 StateStore) into
//! PostHog. Three events, minimum surface, arch spec §5:
//!
//! | Event                        | Fired at                    | Payload                                                                          |
//! |------------------------------|-----------------------------|----------------------------------------------------------------------------------|
//! | `session_intended`           | ∅ → intended                | `{ meeting_id, intent_source, intent_at }`                                       |
//! | `session_capturing_started`  | intended → capturing        | `{ meeting_id, latency_ms, intent_source }`                                      |
//! | `session_terminal`           | any → terminal              | `{ meeting_id, terminal_state, failure_reason?, duration_ms, intent_source }`    |
//!
//! Payload keys are snake_case across the board — matches the DB column
//! convention and the PostHog dashboards Magnus's ship-bar reads.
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
            let props = build_intended_props(
                &event.meeting_id,
                event.intent_source.as_deref(),
                &event.timestamp,
            );
            let _ = client.track_event("session_intended", Some(props)).await;
        }
        "capturing" => {
            let (intent_source, latency_ms) = match read_meeting_snapshot(pool, &event.meeting_id)
                .await
            {
                Ok(Some(m)) => {
                    let latency = match (&m.intent_at, &m.started_at) {
                        (Some(intent), Some(started)) => elapsed_ms(intent, started),
                        _ => None,
                    };
                    (m.intent_source, latency)
                }
                _ => (None, None),
            };
            let props =
                build_capturing_props(&event.meeting_id, intent_source.as_deref(), latency_ms);
            let _ = client
                .track_event("session_capturing_started", Some(props))
                .await;
        }
        state if TERMINAL_STATES.contains(&state) => {
            let (intent_source, duration_ms) = match MeetingsRepository::get_meeting_metadata(
                pool,
                &event.meeting_id,
            )
            .await
            {
                Ok(Some(m)) => {
                    let duration = match (&m.started_at, &m.ended_at) {
                        (Some(start), Some(end)) => elapsed_ms(start, end),
                        _ => None,
                    };
                    (m.intent_source, duration)
                }
                _ => (None, None),
            };
            let props = build_terminal_props(
                &event.meeting_id,
                state,
                event.failure_reason.as_deref(),
                intent_source.as_deref(),
                duration_ms,
            );
            let _ = client.track_event("session_terminal", Some(props)).await;
        }
        // `finalizing` produces no analytics event by design — the funnel
        // Magnus's ship-bar reads is `intended → capturing_started → terminal`.
        _ => {}
    }
}

/// Property map for `session_intended`. Extracted so the payload shape can be
/// asserted in unit tests without instantiating the PostHog client.
fn build_intended_props(
    meeting_id: &str,
    intent_source: Option<&str>,
    intent_at: &str,
) -> HashMap<String, String> {
    let mut props = HashMap::new();
    props.insert("meeting_id".into(), meeting_id.to_string());
    if let Some(src) = intent_source {
        props.insert("intent_source".into(), src.to_string());
    }
    props.insert("intent_at".into(), intent_at.to_string());
    props
}

/// Property map for `session_capturing_started`. Latency is optional so an
/// unparseable / missing timestamp doesn't drop the whole event.
fn build_capturing_props(
    meeting_id: &str,
    intent_source: Option<&str>,
    latency_ms: Option<i64>,
) -> HashMap<String, String> {
    let mut props = HashMap::new();
    props.insert("meeting_id".into(), meeting_id.to_string());
    if let Some(src) = intent_source {
        props.insert("intent_source".into(), src.to_string());
    }
    if let Some(ms) = latency_ms {
        props.insert("latency_ms".into(), ms.to_string());
    }
    props
}

/// Property map for `session_terminal`. `failure_reason` present iff the
/// terminal state is `failed` — arch §4 keeps raw errors out of the row.
fn build_terminal_props(
    meeting_id: &str,
    terminal_state: &str,
    failure_reason: Option<&str>,
    intent_source: Option<&str>,
    duration_ms: Option<i64>,
) -> HashMap<String, String> {
    let mut props = HashMap::new();
    props.insert("meeting_id".into(), meeting_id.to_string());
    props.insert("terminal_state".into(), terminal_state.to_string());
    if let Some(reason) = failure_reason {
        props.insert("failure_reason".into(), reason.to_string());
    }
    if let Some(src) = intent_source {
        props.insert("intent_source".into(), src.to_string());
    }
    if let Some(ms) = duration_ms {
        props.insert("duration_ms".into(), ms.to_string());
    }
    props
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

    // Per-event payload-shape assertions. Each one verifies exact key
    // membership (snake_case) and value types the PostHog dashboards read.
    // These lock the frozen contract the bet's metadata.posthog_query names.

    #[test]
    fn intended_payload_shape_is_snake_case() {
        let props = build_intended_props("m1", Some("ios-notification"), "2026-08-01T10:00:00Z");
        assert_eq!(props.get("meeting_id").map(String::as_str), Some("m1"));
        assert_eq!(
            props.get("intent_source").map(String::as_str),
            Some("ios-notification")
        );
        assert_eq!(
            props.get("intent_at").map(String::as_str),
            Some("2026-08-01T10:00:00Z")
        );
        // Nothing else — the intended payload is a fixed 3-tuple.
        let keys: std::collections::BTreeSet<&str> =
            props.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["intent_at", "intent_source", "meeting_id"]
                .iter()
                .copied()
                .collect()
        );
    }

    #[test]
    fn intended_payload_omits_intent_source_when_absent() {
        let props = build_intended_props("m1", None, "2026-08-01T10:00:00Z");
        assert!(!props.contains_key("intent_source"));
        assert!(props.contains_key("meeting_id"));
        assert!(props.contains_key("intent_at"));
    }

    #[test]
    fn capturing_started_payload_shape_is_snake_case() {
        let props = build_capturing_props("m1", Some("meeting-start-t=0"), Some(2500));
        assert_eq!(props.get("meeting_id").map(String::as_str), Some("m1"));
        assert_eq!(
            props.get("intent_source").map(String::as_str),
            Some("meeting-start-t=0")
        );
        assert_eq!(props.get("latency_ms").map(String::as_str), Some("2500"));
        // Assert snake_case, not camelCase.
        assert!(!props.contains_key("latencyMs"));
        assert!(!props.contains_key("meetingId"));

        let keys: std::collections::BTreeSet<&str> =
            props.keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["intent_source", "latency_ms", "meeting_id"]
                .iter()
                .copied()
                .collect()
        );
    }

    #[test]
    fn capturing_started_payload_omits_latency_when_unavailable() {
        // Real capture path: pre-migration row with no intent_at → latency
        // can't be computed, but the event still fires with meeting_id.
        let props = build_capturing_props("m1", Some("manual"), None);
        assert!(!props.contains_key("latency_ms"));
        assert_eq!(props.get("meeting_id").map(String::as_str), Some("m1"));
    }

    #[test]
    fn terminal_payload_shape_is_snake_case_for_failed() {
        let props = build_terminal_props(
            "m1",
            "failed",
            Some("mic_access_denied"),
            Some("ios-notification"),
            Some(12000),
        );
        assert_eq!(props.get("meeting_id").map(String::as_str), Some("m1"));
        assert_eq!(
            props.get("terminal_state").map(String::as_str),
            Some("failed")
        );
        assert_eq!(
            props.get("failure_reason").map(String::as_str),
            Some("mic_access_denied")
        );
        assert_eq!(
            props.get("intent_source").map(String::as_str),
            Some("ios-notification")
        );
        assert_eq!(
            props.get("duration_ms").map(String::as_str),
            Some("12000")
        );
        // Snake_case guard.
        assert!(!props.contains_key("terminalState"));
        assert!(!props.contains_key("durationMs"));
    }

    #[test]
    fn terminal_payload_omits_failure_reason_for_saved() {
        // Saved is a clean terminal — no failure_reason should serialize.
        let props =
            build_terminal_props("m1", "saved", None, Some("manual"), Some(60_000));
        assert!(!props.contains_key("failure_reason"));
        assert_eq!(
            props.get("terminal_state").map(String::as_str),
            Some("saved")
        );
    }

    #[test]
    fn terminal_payload_omits_failure_reason_for_stopped() {
        // User-initiated abort — no failure_reason.
        let props =
            build_terminal_props("m1", "stopped", None, Some("manual"), Some(3_000));
        assert!(!props.contains_key("failure_reason"));
    }
}
