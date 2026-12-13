use serde::Serialize;

/// One transcript row attributed to a speaker, included in
/// `TranscriptionCompletedPayload::speaker_segments` only when diarization
/// resolved to `completed`.
#[derive(Debug, Clone, Serialize)]
pub struct DiarizedSegment {
    pub transcript_id: String,
    pub speaker_id: String,
    pub speaker_name: String,
    pub audio_start_time: Option<f64>,
    pub audio_end_time: Option<f64>,
}

/// Payload for the `transcription.completed` event. `transcript_text` is only
/// populated when a given webhook's `payload_mode` is `full_content` — see
/// [`WebhookEvent::to_json`].
///
/// `diarization_status` is whatever terminal state triggered this dispatch --
/// `unavailable`/`failed` resolved synchronously in `api_save_transcript`, or
/// `completed`/`failed` resolved later by `run_diarization` once the
/// background job actually finishes. `speaker_segments` is only populated
/// when that status is `completed`. Several call sites can independently
/// reach a terminal state for the same meeting (the synchronous fallback,
/// the background job, the startup sweep), so
/// `dispatch_transcription_completed_webhook` claims a one-time dispatch
/// slot per meeting before sending -- callers after the first are a no-op,
/// which is what makes this "sent once diarization reaches a terminal
/// state" true rather than just documented.
#[derive(Debug, Clone, Serialize)]
pub struct TranscriptionCompletedPayload {
    pub meeting_id: String,
    pub meeting_title: String,
    pub segment_count: usize,
    pub folder_path: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transcript_text: Option<String>,
    pub diarization_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_segments: Option<Vec<DiarizedSegment>>,
}

/// The extensible event registry for broadcast events (every enabled webhook
/// subscribed to the type). `outcome.created` / `outcome.updated` are not in
/// here: an outcome goes to one chosen destination, by tap or by tag rule, with
/// a body shaped per destination -- see `webhooks::outcome`.
/// Adding a future event (meeting.created,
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
    /// fields unless `payload_mode` is `"full_content"`: the transcript text, the
    /// local folder path (it names the person's disk layout) and the speaker
    /// names. Metadata-only keeps ids, counts, timings and the diarization status.
    pub fn to_json(&self, payload_mode: &str) -> serde_json::Value {
        match self {
            WebhookEvent::TranscriptionCompleted(payload) => {
                let mut value =
                    serde_json::to_value(payload).unwrap_or_else(|_| serde_json::json!({}));
                if payload_mode != "full_content" {
                    if let Some(obj) = value.as_object_mut() {
                        obj.remove("transcript_text");
                        obj.remove("folder_path");
                        if let Some(segments) =
                            obj.get_mut("speaker_segments").and_then(|v| v.as_array_mut())
                        {
                            for segment in segments {
                                if let Some(segment) = segment.as_object_mut() {
                                    segment.remove("speaker_name");
                                }
                            }
                        }
                    }
                }
                value
            }
            WebhookEvent::TestPing(value) => value.clone(),
        }
    }
}
