//! The outcome payload: what a destination receives when a meeting's outcome
//! is sent, by tap ("Send to <destination>") or by the tag's rule.
//!
//! ```text
//! { session: {id, title, startedAt, duration, languages, tag},
//!   outcome: {summary, decisions[], actions[], notes[]},
//!   transcript?: [{t, speaker, text, edited}], consent?: {...},
//!   device: {model, appVersion}, sentAt }
//! ```
//!
//! Signed and delivered by the existing `delivery_worker` (HMAC over
//! `"{timestamp}.{body}"`, `X-Skjald-Signature: sha256=<hmac>`), with
//! `X-Skjald-Event` set to `outcome.created`, or `outcome.updated` when this
//! destination already has this meeting's outcome. The recording never travels.

use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::transcript_edit::{apply_edits, TranscriptEditsRepository};
use crate::database::repositories::webhook::{OUTCOME_CREATED, OUTCOME_UPDATED};
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
// Moved to `skjald-core` (the session screen shows the outcome); re-exported so paths are unchanged.
pub use skjald_core::sessions::outcome::{list_item_text, load_outcome, parse_outcome_markdown, split_owner, split_timestamp, OutcomeContent};
use crate::webhooks::delivery_worker;
use serde::Serialize;
use sqlx::SqlitePool;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub model: String,
    pub app_version: String,
}

impl DeviceInfo {
    pub fn current(app_version: impl Into<String>) -> Self {
        Self {
            model: device_model(),
            app_version: app_version.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionPart {
    id: String,
    title: String,
    started_at: String,
    duration: f64,
    languages: Vec<String>,
    tag: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct OutcomePart {
    summary: String,
    decisions: Vec<String>,
    actions: Vec<String>,
    notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
struct TranscriptLinePart {
    t: f64,
    speaker: String,
    text: String,
    edited: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomePayload {
    session: SessionPart,
    outcome: OutcomePart,
    #[serde(skip_serializing_if = "Option::is_none")]
    transcript: Option<Vec<TranscriptLinePart>>,
    /// Only when the destination allows it and the meeting has a record
    /// (imported audio has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    consent: Option<crate::database::repositories::recording_extras::ConsentRecord>,
    device: DeviceInfo,
    sent_at: String,
}

/// Builds the JSON body for one destination. The transcript is included only
/// when the destination allows it; corrected lines carry `edited: true`.
pub async fn build_outcome_payload(
    pool: &SqlitePool,
    meeting_id: &str,
    webhook: &Webhook,
    device: &DeviceInfo,
) -> Result<serde_json::Value, String> {
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting: {}", e))?
        .ok_or_else(|| "Meeting not found".to_string())?;
    let outcome = load_outcome(pool, meeting_id)
        .await?
        .ok_or_else(|| "This meeting has no outcome yet".to_string())?;
    let lines = MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load transcript: {}", e))?;

    let started_at = meeting
        .started_at
        .clone()
        .unwrap_or_else(|| meeting.created_at.0.to_rfc3339());
    let duration = recording_duration(
        meeting.started_at.as_deref(),
        meeting.ended_at.as_deref(),
        lines.iter().filter_map(|l| l.audio_end_time),
    );

    let transcript = if webhook.send_transcript() {
        let edits = TranscriptEditsRepository::list_for_meeting(pool, meeting_id)
            .await
            .map_err(|e| format!("Failed to load transcript corrections: {}", e))?;
        let resolved = apply_edits(&lines, &edits);
        let speaker_ids: Vec<String> = resolved
            .iter()
            .filter_map(|l| l.speaker_id.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let names: HashMap<String, String> = SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids)
            .await
            .map_err(|e| format!("Failed to load speakers: {}", e))?
            .into_iter()
            .map(|s| (s.id, s.display_name))
            .collect();
        let mut letters = SpeakerLetters::default();
        Some(
            resolved
                .into_iter()
                .map(|l| TranscriptLinePart {
                    t: l.t.unwrap_or(0.0),
                    speaker: match l.speaker_id.as_ref().and_then(|id| names.get(id)) {
                        Some(name) if !name.trim().is_empty() => name.clone(),
                        _ => letters.label(l.speaker_id.as_deref()),
                    },
                    text: l.text,
                    edited: l.edited,
                })
                .collect(),
        )
    } else {
        None
    };

    let extras = crate::database::repositories::recording_extras::RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load notes and consent: {}", e))?;
    let mut notes: Vec<String> = extras.notes.iter().map(|n| n.text.clone()).collect();
    notes.extend(load_notes(pool, meeting_id).await?);

    let payload = OutcomePayload {
        session: SessionPart {
            id: meeting.id.clone(),
            title: meeting.title.clone(),
            started_at,
            duration,
            // Per-meeting spoken languages are not recorded yet; the transcript
            // path does not persist a language per line.
            languages: vec![],
            tag: meeting.tag.clone(),
        },
        outcome: OutcomePart {
            summary: outcome.summary,
            decisions: outcome.decisions,
            actions: outcome.actions,
            notes,
        },
        transcript,
        consent: if webhook.send_consent { extras.consent } else { None },
        device: device.clone(),
        sent_at: chrono::Utc::now().to_rfc3339(),
    };
    serde_json::to_value(payload).map_err(|e| format!("Failed to serialize outcome payload: {}", e))
}

/// Queues and starts one outcome delivery. `outcome.updated` when this
/// destination already received this meeting's outcome, else `outcome.created`.
pub async fn send_outcome(
    pool: &SqlitePool,
    meeting_id: &str,
    webhook: Webhook,
    device: &DeviceInfo,
) -> Result<WebhookDelivery, String> {
    let already = WebhookDeliveriesRepository::has_delivered_outcome(pool, meeting_id, &webhook.id)
        .await
        .map_err(|e| format!("Failed to check earlier sends: {}", e))?;
    let event_type = if already { OUTCOME_UPDATED } else { OUTCOME_CREATED };

    let payload = build_outcome_payload(pool, meeting_id, &webhook, device).await?;
    let body = serde_json::to_string(&payload)
        .map_err(|e| format!("Failed to serialize outcome payload: {}", e))?;

    let delivery = WebhookDeliveriesRepository::create_pending_for_meeting(
        pool,
        &webhook.id,
        event_type,
        &body,
        &webhook.payload_mode,
        Some(meeting_id),
    )
    .await
    .map_err(|e| format!("Failed to queue outcome delivery: {}", e))?;

    delivery_worker::spawn_attempt(pool.clone(), webhook, delivery.clone());
    Ok(delivery)
}

/// Waits (bounded) for a delivery's first attempt to be recorded, so callers
/// can tell "sent" from "retrying" without blocking indefinitely.
pub async fn wait_for_first_attempt(
    pool: &SqlitePool,
    delivery_id: &str,
    timeout: std::time::Duration,
) -> Option<WebhookDelivery> {
    let start = std::time::Instant::now();
    loop {
        match WebhookDeliveriesRepository::get(pool, delivery_id).await {
            Ok(Some(d)) if d.attempt_count > 0 => return Some(d),
            Ok(Some(_)) => {}
            _ => return None,
        }
        if start.elapsed() >= timeout {
            return None;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
}

/// Notes from the desktop notes editor, one entry per non-empty line, list
/// markers removed (notes typed during a v2 recording come from
/// `meeting_typed_notes` instead).
async fn load_notes(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<String>, String> {
    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT notes_markdown FROM meeting_notes WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| format!("Failed to load notes: {}", e))?;
    Ok(row
        .and_then(|r| r.0)
        .map(|md| md.lines().filter_map(list_item_text).collect())
        .unwrap_or_default())
}

fn recording_duration(
    started_at: Option<&str>,
    ended_at: Option<&str>,
    line_ends: impl Iterator<Item = f64>,
) -> f64 {
    let parse = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    if let (Some(start), Some(end)) = (started_at.and_then(parse), ended_at.and_then(parse)) {
        let secs = (end - start).num_milliseconds() as f64 / 1000.0;
        if secs > 0.0 {
            return secs;
        }
    }
    line_ends.fold(0.0, f64::max)
}

/// "Speaker A", "Speaker B", … by first appearance, for unnamed voices.
#[derive(Default)]
struct SpeakerLetters(HashMap<Option<String>, String>);

impl SpeakerLetters {
    fn label(&mut self, id: Option<&str>) -> String {
        let n = self.0.len();
        self.0
            .entry(id.map(str::to_owned))
            .or_insert_with(|| {
                let suffix = if n < 26 {
                    ((b'A' + n as u8) as char).to_string()
                } else {
                    (n + 1).to_string()
                };
                format!("Speaker {}", suffix)
            })
            .clone()
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn device_model() -> String {
    sysctl_string("hw.model").unwrap_or_else(|| "Mac".to_string())
}

#[cfg(target_os = "ios")]
pub(crate) fn device_model() -> String {
    sysctl_string("hw.machine").unwrap_or_else(|| "iOS".to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) fn device_model() -> String {
    std::env::consts::OS.to_string()
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn sysctl_string(name: &str) -> Option<String> {
    use std::ffi::{c_char, c_int, c_void, CString};
    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }
    let name = CString::new(name).ok()?;
    let mut len: usize = 0;
    // SAFETY: first call only queries the length; second writes at most `len` bytes into `buf`.
    unsafe {
        if sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) != 0 || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len];
        if sysctlbyname(name.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) != 0 {
            return None;
        }
        buf.truncate(len);
        let s = String::from_utf8_lossy(&buf).trim_end_matches('\0').to_string();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::tag::TagsRepository;
    use crate::database::repositories::transcript_edit::TranscriptEditsRepository;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::test_support::{test_pool, TestReceiver};
    use chrono::Utc;
    use std::time::Duration;

    const MD: &str = "**Summary**\n\nScope for Q3 was cut to two things.\n\n**Key Decisions**\n\n- Launch date moves to 12 September.\n- **Danish** onboarding ships first.\n\n**Action Items**\n\n1. Re-cut the QA plan\n2. [ ] Ask Bergman for the price band\n\n**Discussion Highlights**\n\nLots of talk.";

    #[test]
    fn speaker_letters_follow_first_appearance() {
        let mut l = SpeakerLetters::default();
        assert_eq!(l.label(Some("x")), "Speaker A");
        assert_eq!(l.label(Some("y")), "Speaker B");
        assert_eq!(l.label(Some("x")), "Speaker A");
        assert_eq!(l.label(None), "Speaker C");
    }

    async fn seed_meeting(pool: &SqlitePool) {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at) VALUES ('m1', 'Roadmap review', ?, ?, ?, ?)",
        )
        .bind(now)
        .bind(now)
        .bind("2026-07-28T14:02:00+00:00")
        .bind("2026-07-28T14:50:00+00:00")
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(now)
            .bind(now)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES
             ('l1', 'm1', 'Vi skærer.', '00:00', 1.0, 3.0, 's1'),
             ('l2', 'm1', 'Lock the scope.', '00:04', 4.0, 6.0, NULL)",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('m1', 'completed', ?, ?, ?)",
        )
        .bind(now)
        .bind(now)
        .bind(serde_json::json!({ "markdown": MD }).to_string())
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO meeting_notes (meeting_id, notes_markdown, created_at, updated_at) VALUES ('m1', '- Bergman price — decide today\n\n- QA week is the real constraint', ?, ?)",
        )
        .bind(now)
        .bind(now)
        .execute(pool)
        .await
        .unwrap();
        TagsRepository::set_meeting_tag(pool, "m1", Some("Roadmap")).await.unwrap();
    }

    fn device() -> DeviceInfo {
        DeviceInfo { model: "Mac15,3".into(), app_version: "1.0.0".into() }
    }

    #[tokio::test]
    async fn payload_without_transcript_has_the_readme_shape() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();

        let v = build_outcome_payload(&pool, "m1", &hook, &device()).await.unwrap();

        assert_eq!(v["session"]["id"], "m1");
        assert_eq!(v["session"]["title"], "Roadmap review");
        assert_eq!(v["session"]["startedAt"], "2026-07-28T14:02:00+00:00");
        assert_eq!(v["session"]["duration"], 2880.0);
        assert_eq!(v["session"]["tag"], "Roadmap");
        assert!(v["session"]["languages"].is_array());
        assert_eq!(v["outcome"]["summary"], "Scope for Q3 was cut to two things.");
        assert_eq!(v["outcome"]["decisions"].as_array().unwrap().len(), 2);
        assert_eq!(v["outcome"]["actions"].as_array().unwrap().len(), 2);
        assert_eq!(v["outcome"]["notes"], serde_json::json!(["Bergman price — decide today", "QA week is the real constraint"]));
        assert!(v.get("transcript").is_none());
        assert_eq!(v["device"]["model"], "Mac15,3");
        assert_eq!(v["device"]["appVersion"], "1.0.0");
        assert!(v["sentAt"].is_string());
    }

    #[tokio::test]
    async fn transcript_is_included_when_allowed_with_edits_applied() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        TranscriptEditsRepository::set(&pool, "m1", "l2", Some("Let's lock the scope."), None).await.unwrap();
        let hook = WebhooksRepository::create_destination(&pool, "CRM webhook", "https://x.test/h", None, true, true)
            .await
            .unwrap();

        let v = build_outcome_payload(&pool, "m1", &hook, &device()).await.unwrap();

        assert_eq!(
            v["transcript"],
            serde_json::json!([
                { "t": 1.0, "speaker": "Mette", "text": "Vi skærer.", "edited": false },
                { "t": 4.0, "speaker": "Speaker A", "text": "Let's lock the scope.", "edited": true },
            ])
        );
    }

    #[tokio::test]
    async fn first_send_is_created_and_a_resend_is_updated() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let receiver = TestReceiver::start().await;
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", &receiver.url, None, false, true)
            .await
            .unwrap();

        let first = send_outcome(&pool, "m1", hook.clone(), &device()).await.unwrap();
        assert_eq!(first.event_type, "outcome.created");
        assert_eq!(first.meeting_id.as_deref(), Some("m1"));
        assert_eq!(first.payload_hash.as_ref().map(String::len), Some(64));
        let done = wait_for_first_attempt(&pool, &first.id, Duration::from_secs(3)).await.unwrap();
        assert_eq!(done.status, "success");

        let second = send_outcome(&pool, "m1", hook, &device()).await.unwrap();
        assert_eq!(second.event_type, "outcome.updated");

        receiver.wait_for(2, Duration::from_secs(3)).await;
        let events: Vec<String> = receiver
            .captured()
            .iter()
            .map(|r| r.headers.get("x-skjald-event").unwrap().to_str().unwrap().to_string())
            .collect();
        assert_eq!(events, vec!["outcome.created", "outcome.updated"]);
    }

    #[tokio::test]
    async fn consent_and_typed_notes_follow_the_destination_flags() {
        use crate::database::repositories::recording_extras::*;
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        let consent = ConsentRecord {
            announced_at: "2026-07-28T14:02:07+00:00".into(),
            region: "DK".into(),
            language: "da".into(),
            wording: "Jeg optager det her møde. Optagelsen og referatet bliver på min telefon.".into(),
            strict: true,
            participants: vec![ConsentParticipant { name: "Mette".into(), agreed: true }],
        };
        RecordingExtrasRepository::save(
            &pool,
            "m1",
            &RecordingExtras {
                consent: Some(consent),
                notes: vec![TypedNote { t: 252.0, text: "Typed live".into() }],
                ..Default::default()
            },
        )
        .await
        .unwrap();

        let with = WebhooksRepository::create_destination(&pool, "A", "https://x.test/a", None, false, true).await.unwrap();
        let without = WebhooksRepository::create_destination(&pool, "B", "https://x.test/b", None, false, false).await.unwrap();

        let v = build_outcome_payload(&pool, "m1", &with, &device()).await.unwrap();
        assert_eq!(v["consent"]["region"], "DK");
        assert_eq!(v["consent"]["announcedAt"], "2026-07-28T14:02:07+00:00");
        assert_eq!(v["consent"]["strict"], true);
        assert_eq!(v["consent"]["participants"][0]["name"], "Mette");
        assert_eq!(v["consent"]["participants"][0]["agreed"], true);
        assert_eq!(v["outcome"]["notes"][0], "Typed live");
        assert_eq!(v["outcome"]["notes"].as_array().unwrap().len(), 3);

        let v = build_outcome_payload(&pool, "m1", &without, &device()).await.unwrap();
        assert!(v.get("consent").is_none());
    }

    #[tokio::test]
    async fn no_outcome_means_nothing_to_send() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        sqlx::query("UPDATE summary_processes SET status = 'PENDING', result = NULL WHERE meeting_id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", "https://x.test/h", None, false, true)
            .await
            .unwrap();
        assert!(build_outcome_payload(&pool, "m1", &hook, &device()).await.is_err());
    }

    #[tokio::test]
    async fn a_failed_rewrite_keeps_the_earlier_outcome() {
        let pool = test_pool().await;
        seed_meeting(&pool).await;
        // The summary service keeps `result` when a rewrite fails or is running.
        for status in ["failed", "PENDING", "cancelled"] {
            sqlx::query("UPDATE summary_processes SET status = ? WHERE meeting_id = 'm1'")
                .bind(status)
                .execute(&pool)
                .await
                .unwrap();
            let outcome = load_outcome(&pool, "m1").await.unwrap();
            assert!(outcome.is_some_and(|o| !o.summary.is_empty()), "status {status}");
        }
    }
}
