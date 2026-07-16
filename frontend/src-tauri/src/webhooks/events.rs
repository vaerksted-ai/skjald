use serde::Serialize;

/// Payload for the `transcription.completed` event. `transcript_text` is only
/// populated when a given webhook's `payload_mode` is `full_content` — see
/// [`WebhookEvent::to_json`].
#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionCompletedPayload {
    pub meeting_id: String,
    pub meeting_title: String,
    pub segment_count: usize,
    pub folder_path: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_text: Option<String>,
}

/// The extensible event registry. Adding a future event (meeting.created,
/// summary.completed, recording.started/stopped, ...) is one new variant +
/// payload struct + one match arm in `event_type`/`to_json`.
#[derive(Debug, Clone)]
pub enum WebhookEvent {
    TranscriptionCompleted(TranscriptionCompletedPayload),
    /// Synthetic event used by `api_send_test_webhook_ping` to exercise the real
    /// signing/HTTP/delivery-log path without waiting for a real meeting.
    TestPing(serde_json::Value),
}

impl WebhookEvent {
    pub fn event_type(&self) -> &'static str {
        match self {
            WebhookEvent::TranscriptionCompleted(_) => "transcription.completed",
            WebhookEvent::TestPing(_) => "test.ping",
        }
    }

    /// Renders the JSON body actually sent on the wire, redacting content-bearing
    /// fields unless `payload_mode` is `"full_content"`.
    pub fn to_json(&self, payload_mode: &str) -> serde_json::Value {
        match self {
            WebhookEvent::TranscriptionCompleted(payload) => {
                let mut value =
                    serde_json::to_value(payload).unwrap_or_else(|_| serde_json::json!({}));
                if payload_mode != "full_content" {
                    if let Some(obj) = value.as_object_mut() {
                        obj.remove("transcript_text");
                    }
                }
                value
            }
            WebhookEvent::TestPing(value) => value.clone(),
        }
    }
}
