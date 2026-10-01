//! Event names and payloads for the record flow. Payloads are camelCase and
//! always carry `meetingId`, so a listener can ignore other sessions.

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Runtime};

pub const OUTCOME_WRITTEN: &str = "outcome-written";
pub const OUTCOME_FAILED: &str = "outcome-failed";
pub const SEND_COMPLETE: &str = "send-complete";
pub const RETRANSCRIPTION_PROGRESS: &str = "retranscription-progress";
pub const RETRANSCRIPTION_COMPLETE: &str = "retranscription-complete";
pub const RETRANSCRIPTION_ERROR: &str = "retranscription-error";

pub fn outcome_written_payload(meeting_id: &str) -> Value {
    json!({ "meetingId": meeting_id })
}

pub fn outcome_failed_payload(meeting_id: &str, error: &str) -> Value {
    json!({ "meetingId": meeting_id, "error": error })
}

pub fn send_complete_payload(
    meeting_id: &str,
    destination_id: &str,
    ok: bool,
    status_code: Option<i64>,
) -> Value {
    json!({
        "meetingId": meeting_id,
        "destinationId": destination_id,
        "ok": ok,
        "statusCode": status_code,
    })
}

/// The retranscription events historically carry `meeting_id` (snake_case);
/// every payload keeps those keys and adds `meetingId` next to them.
pub fn retranscription_progress_payload(
    meeting_id: &str,
    stage: &str,
    progress: u32,
    message: &str,
) -> Value {
    json!({
        "meeting_id": meeting_id,
        "meetingId": meeting_id,
        "stage": stage,
        "progress_percentage": progress,
        "progressPercentage": progress,
        "message": message,
    })
}

pub fn retranscription_complete_payload(
    meeting_id: &str,
    segments_count: usize,
    duration_seconds: f64,
    language: Option<&str>,
    mode: &str,
) -> Value {
    json!({
        "meeting_id": meeting_id,
        "meetingId": meeting_id,
        "segments_count": segments_count,
        "duration_seconds": duration_seconds,
        "language": language,
        // "full" for a re-transcription, "rest" for "Transcribe the rest".
        "mode": mode,
    })
}

pub fn retranscription_error_payload(meeting_id: &str, error: &str) -> Value {
    json!({ "meeting_id": meeting_id, "meetingId": meeting_id, "error": error })
}

pub fn emit_outcome_written<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let _ = app.emit(OUTCOME_WRITTEN, outcome_written_payload(meeting_id));
}

pub fn emit_outcome_failed<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, error: &str) {
    let _ = app.emit(OUTCOME_FAILED, outcome_failed_payload(meeting_id, error));
}

pub fn emit_send_complete<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    destination_id: &str,
    ok: bool,
    status_code: Option<i64>,
) {
    let _ = app.emit(
        SEND_COMPLETE,
        send_complete_payload(meeting_id, destination_id, ok, status_code),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_events_are_camel_case() {
        assert_eq!(outcome_written_payload("m1"), json!({ "meetingId": "m1" }));
        assert_eq!(
            outcome_failed_payload("m1", "model exploded"),
            json!({ "meetingId": "m1", "error": "model exploded" })
        );
    }

    #[test]
    fn send_complete_carries_status_code_or_null() {
        assert_eq!(
            send_complete_payload("m1", "d1", true, Some(204)),
            json!({ "meetingId": "m1", "destinationId": "d1", "ok": true, "statusCode": 204 })
        );
        let unreachable = send_complete_payload("m1", "d1", false, None);
        assert_eq!(unreachable["ok"], false);
        assert!(unreachable["statusCode"].is_null());
    }

    #[test]
    fn retranscription_payloads_keep_snake_keys_and_add_meeting_id() {
        let p = retranscription_progress_payload("m1", "transcribing", 40, "x");
        assert_eq!(p["meeting_id"], "m1");
        assert_eq!(p["meetingId"], "m1");
        assert_eq!(p["stage"], "transcribing");
        assert_eq!(p["progress_percentage"], 40);
        let c = retranscription_complete_payload("m1", 7, 62.5, Some("da"), "rest");
        assert_eq!(c["meetingId"], "m1");
        assert_eq!(c["segments_count"], 7);
        assert_eq!(c["mode"], "rest");
        let e = retranscription_error_payload("m1", "boom");
        assert_eq!(e["meetingId"], "m1");
        assert_eq!(e["error"], "boom");
    }
}
