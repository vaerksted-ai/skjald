use crate::database::models::Transcript;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::webhooks::delivery_worker;
use crate::webhooks::events::{DiarizedSegment, TranscriptionCompletedPayload, WebhookEvent};
use log::error;
use sqlx::SqlitePool;
use tracing::info;

/// Looks up enabled subscribers for this event's type, persists one pending
/// delivery row per subscriber, then spawns the actual HTTP attempts. Runs
/// entirely inside `tokio::spawn`, so a slow DB lookup or unreachable endpoint
/// can never delay the caller (e.g. `api_save_transcript`'s response).
pub fn spawn_dispatch(pool: SqlitePool, event: WebhookEvent) {
    tokio::spawn(async move {
        let event_type = event.event_type();

        let webhooks = match WebhooksRepository::find_enabled_for_event(&pool, event_type).await {
            Ok(webhooks) => webhooks,
            Err(e) => {
                error!(
                    "Failed to look up webhooks for event '{}': {}",
                    event_type, e
                );
                return;
            }
        };

        if webhooks.is_empty() {
            return;
        }

        info!(
            "Dispatching '{}' event to {} webhook(s)",
            event_type,
            webhooks.len()
        );

        for webhook in webhooks {
            let payload_value = event.to_json(&webhook.payload_mode);
            let payload_str = match serde_json::to_string(&payload_value) {
                Ok(s) => s,
                Err(e) => {
                    error!("Failed to serialize webhook payload: {}", e);
                    continue;
                }
            };

            let delivery = match WebhookDeliveriesRepository::create_pending(
                &pool,
                &webhook.id,
                event_type,
                &payload_str,
                &webhook.payload_mode,
            )
            .await
            {
                Ok(delivery) => delivery,
                Err(e) => {
                    error!("Failed to create webhook delivery row: {}", e);
                    continue;
                }
            };

            delivery_worker::spawn_attempt(pool.clone(), webhook, delivery);
        }
    });
}

/// Loads a meeting's metadata and transcripts and dispatches the
/// `transcription.completed` event, for every diarization terminal-state
/// transition: the two purely-synchronous outcomes `api_save_transcript`
/// resolves itself (`unavailable`, or `failed` if `start_diarization` never
/// even managed to spawn), and the real `completed`/`failed` outcomes
/// `run_diarization` resolves later in the background. A meeting deleted
/// concurrently (no row found) is a silent no-op -- there's no one left to
/// notify. Because those call sites (plus the startup sweep) can race or
/// otherwise both reach a terminal state for the same meeting, this claims
/// a one-time dispatch slot via `try_claim_transcription_webhook_dispatch`
/// before sending anything -- only the first caller for a given meeting
/// actually dispatches.
pub async fn dispatch_transcription_completed_webhook(
    pool: &SqlitePool,
    meeting_id: &str,
    diarization_status: &str,
) {
    let meeting = match MeetingsRepository::get_meeting_metadata(pool, meeting_id).await {
        Ok(Some(meeting)) => meeting,
        Ok(None) => return,
        Err(e) => {
            error!(
                "Failed to load meeting {} for webhook dispatch: {}",
                meeting_id, e
            );
            return;
        }
    };

    let transcripts = match MeetingsRepository::get_all_meeting_transcripts(pool, meeting_id).await
    {
        Ok(t) => t,
        Err(e) => {
            error!(
                "Failed to load transcripts for meeting {} webhook dispatch: {}",
                meeting_id, e
            );
            return;
        }
    };

    match MeetingsRepository::try_claim_transcription_webhook_dispatch(pool, meeting_id).await {
        Ok(true) => {}
        Ok(false) => {
            info!(
                "Skipping transcription.completed dispatch for meeting {}: already dispatched",
                meeting_id
            );
            return;
        }
        Err(e) => {
            error!(
                "Failed to claim transcription.completed dispatch for meeting {}: {}",
                meeting_id, e
            );
            return;
        }
    }

    let speaker_segments = if diarization_status == "completed" {
        load_speaker_segments(pool, &transcripts).await
    } else {
        None
    };

    let transcript_text = transcripts
        .iter()
        .map(|t| t.transcript.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    spawn_dispatch(
        pool.clone(),
        WebhookEvent::TranscriptionCompleted(TranscriptionCompletedPayload {
            meeting_id: meeting_id.to_string(),
            meeting_title: meeting.title,
            segment_count: transcripts.len(),
            folder_path: meeting.folder_path,
            created_at: meeting.created_at.0,
            transcript_text: Some(transcript_text),
            diarization_status: diarization_status.to_string(),
            speaker_segments,
        }),
    );
}

/// Builds the speaker-attributed segment list for the webhook payload. Only
/// called once diarization_status has already resolved to `completed`, so
/// every transcript row is expected to carry a speaker_id -- rows that
/// somehow don't are skipped rather than sent with a placeholder identity.
async fn load_speaker_segments(
    pool: &SqlitePool,
    transcripts: &[Transcript],
) -> Option<Vec<DiarizedSegment>> {
    let speaker_ids: Vec<String> = transcripts
        .iter()
        .filter_map(|t| t.speaker_id.clone())
        .collect::<std::collections::HashSet<_>>()
        .into_iter()
        .collect();
    let speaker_names: std::collections::HashMap<String, String> =
        match SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids).await {
            Ok(speakers) => speakers.into_iter().map(|s| (s.id, s.display_name)).collect(),
            Err(e) => {
                error!("Failed to load speaker names for webhook dispatch: {}", e);
                return None;
            }
        };

    Some(
        transcripts
            .iter()
            .filter_map(|t| {
                let speaker_id = t.speaker_id.clone()?;
                let speaker_name = speaker_names.get(&speaker_id)?.clone();
                Some(DiarizedSegment {
                    transcript_id: t.id.clone(),
                    speaker_id,
                    speaker_name,
                    audio_start_time: t.audio_start_time,
                    audio_end_time: t.audio_end_time,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::{test_pool, TestReceiver};
    use std::time::Duration;

    async fn create_webhook(pool: &SqlitePool, url: &str, event_types: &[&str]) -> crate::database::models::Webhook {
        create_webhook_with_mode(pool, url, event_types, "metadata_only").await
    }

    async fn create_webhook_with_mode(
        pool: &SqlitePool,
        url: &str,
        event_types: &[&str],
        payload_mode: &str,
    ) -> crate::database::models::Webhook {
        let event_types: Vec<String> = event_types.iter().map(|s| s.to_string()).collect();
        WebhooksRepository::create(pool, url, None, &event_types, payload_mode)
            .await
            .unwrap()
    }

    fn ping_event() -> WebhookEvent {
        WebhookEvent::TestPing(serde_json::json!({"message": "hi"}))
    }

    #[tokio::test]
    async fn delivers_to_every_enabled_subscriber_of_the_event() {
        let pool = test_pool().await;
        let receiver_a = TestReceiver::start().await;
        let receiver_b = TestReceiver::start().await;
        create_webhook(&pool, &receiver_a.url, &["test.ping"]).await;
        create_webhook(&pool, &receiver_b.url, &["test.ping"]).await;

        spawn_dispatch(pool.clone(), ping_event());

        receiver_a.wait_for(1, Duration::from_secs(2)).await;
        receiver_b.wait_for(1, Duration::from_secs(2)).await;
        assert_eq!(receiver_a.captured().len(), 1);
        assert_eq!(receiver_b.captured().len(), 1);

        let (_, total) = WebhookDeliveriesRepository::list(&pool, None, 10, 0).await.unwrap();
        assert_eq!(total, 2);
    }

    #[tokio::test]
    async fn skips_disabled_webhooks() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        let webhook = create_webhook(&pool, &receiver.url, &["test.ping"]).await;
        WebhooksRepository::set_enabled(&pool, &webhook.id, false)
            .await
            .unwrap();

        spawn_dispatch(pool.clone(), ping_event());
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(receiver.captured().is_empty());
        let (_, total) = WebhookDeliveriesRepository::list(&pool, None, 10, 0).await.unwrap();
        assert_eq!(total, 0);
    }

    #[tokio::test]
    async fn skips_webhooks_not_subscribed_to_this_event_type() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url, &["transcription.completed"]).await;

        spawn_dispatch(pool.clone(), ping_event()); // event_type is "test.ping"
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(receiver.captured().is_empty());
        let (_, total) = WebhookDeliveriesRepository::list(&pool, None, 10, 0).await.unwrap();
        assert_eq!(total, 0);
    }

    #[tokio::test]
    async fn does_nothing_when_no_webhooks_are_registered() {
        let pool = test_pool().await;
        // Just proves this doesn't panic when the subscriber lookup is empty.
        spawn_dispatch(pool.clone(), ping_event());
        tokio::time::sleep(Duration::from_millis(200)).await;

        let (_, total) = WebhookDeliveriesRepository::list(&pool, None, 10, 0).await.unwrap();
        assert_eq!(total, 0);
    }

    async fn insert_meeting(pool: &SqlitePool, id: &str, title: &str) {
        let now = chrono::Utc::now();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(title)
        .bind(now)
        .bind(now)
        .bind(Option::<String>::None)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn insert_transcript(
        pool: &SqlitePool,
        id: &str,
        meeting_id: &str,
        text: &str,
        speaker_id: Option<&str>,
    ) {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, speaker_id, audio_start_time, audio_end_time)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(meeting_id)
        .bind(text)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(speaker_id)
        .bind(0.0_f64)
        .bind(1.0_f64)
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn dispatch_completed_includes_speaker_segments() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook_with_mode(&pool, &receiver.url, &["transcription.completed"], "full_content").await;

        insert_meeting(&pool, "meeting-1", "Weekly Sync").await;
        SpeakersRepository::create_speaker(&pool, "speaker-1", "Alice")
            .await
            .unwrap();
        insert_transcript(&pool, "t1", "meeting-1", "hello", Some("speaker-1")).await;
        insert_transcript(&pool, "t2", "meeting-1", "world", None).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-1", "completed").await;

        receiver.wait_for(1, Duration::from_secs(2)).await;
        let captured = receiver.captured();
        assert_eq!(captured.len(), 1);
        let body: serde_json::Value = serde_json::from_str(&captured[0].body).unwrap();
        assert_eq!(body["meeting_id"], "meeting-1");
        assert_eq!(body["diarization_status"], "completed");
        assert_eq!(body["segment_count"], 2);
        let segments = body["speaker_segments"].as_array().unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0]["speaker_name"], "Alice");
    }

    #[tokio::test]
    async fn metadata_only_drops_folder_path_and_speaker_names() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url, &["transcription.completed"]).await;

        insert_meeting(&pool, "meeting-4", "Budget").await;
        sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
            .bind("/Users/someone/Meetings/Budget")
            .bind("meeting-4")
            .execute(&pool)
            .await
            .unwrap();
        SpeakersRepository::create_speaker(&pool, "speaker-4", "Alice")
            .await
            .unwrap();
        insert_transcript(&pool, "t1", "meeting-4", "hello", Some("speaker-4")).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-4", "completed").await;

        receiver.wait_for(1, Duration::from_secs(2)).await;
        let raw = receiver.captured()[0].body.clone();
        let body: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(body.get("folder_path").is_none());
        assert!(body.get("transcript_text").is_none());
        assert_eq!(body["speaker_segments"].as_array().unwrap().len(), 1);
        assert!(!raw.contains("Alice"));
        assert!(!raw.contains("/Users/someone"));
    }

    #[tokio::test]
    async fn full_content_keeps_folder_path() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook_with_mode(&pool, &receiver.url, &["transcription.completed"], "full_content").await;

        insert_meeting(&pool, "meeting-5", "Budget").await;
        sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
            .bind("/Users/someone/Meetings/Budget")
            .bind("meeting-5")
            .execute(&pool)
            .await
            .unwrap();
        insert_transcript(&pool, "t1", "meeting-5", "hello", None).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-5", "completed").await;

        receiver.wait_for(1, Duration::from_secs(2)).await;
        let body: serde_json::Value = serde_json::from_str(&receiver.captured()[0].body).unwrap();
        assert_eq!(body["folder_path"], "/Users/someone/Meetings/Budget");
        assert_eq!(body["transcript_text"], "hello");
    }

    #[tokio::test]
    async fn dispatch_non_completed_status_omits_speaker_segments() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url, &["transcription.completed"]).await;

        insert_meeting(&pool, "meeting-2", "Standup").await;
        insert_transcript(&pool, "t1", "meeting-2", "hello", None).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-2", "failed").await;

        receiver.wait_for(1, Duration::from_secs(2)).await;
        let body: serde_json::Value = serde_json::from_str(&receiver.captured()[0].body).unwrap();
        assert_eq!(body["diarization_status"], "failed");
        assert!(body.get("speaker_segments").is_none());
    }

    #[tokio::test]
    async fn dispatch_is_a_noop_for_a_meeting_that_no_longer_exists() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url, &["transcription.completed"]).await;

        dispatch_transcription_completed_webhook(&pool, "does-not-exist", "completed").await;
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(receiver.captured().is_empty());
    }

    #[tokio::test]
    async fn a_second_dispatch_for_the_same_meeting_is_skipped() {
        // Regression test for PR #27: the synchronous `unavailable` fallback,
        // `run_diarization`'s own terminal-state dispatch, and the startup
        // sweep can all call dispatch_transcription_completed_webhook for the
        // same meeting_id. Only the first should actually deliver anything.
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url, &["transcription.completed"]).await;

        insert_meeting(&pool, "meeting-3", "Retried Meeting").await;
        insert_transcript(&pool, "t1", "meeting-3", "hello", None).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-3", "unavailable").await;
        receiver.wait_for(1, Duration::from_secs(2)).await;

        dispatch_transcription_completed_webhook(&pool, "meeting-3", "completed").await;
        tokio::time::sleep(Duration::from_millis(300)).await;

        let captured = receiver.captured();
        assert_eq!(
            captured.len(),
            1,
            "the second dispatch for an already-dispatched meeting must be a no-op"
        );
        let body: serde_json::Value = serde_json::from_str(&captured[0].body).unwrap();
        assert_eq!(body["diarization_status"], "unavailable");
    }
}
