//! Live cross-repo E2E smoke test for the Skjald -> Maskin webhook
//! integration. Fires Skjald's *real* production webhook code
//! (`dispatcher::dispatch_transcription_completed_webhook` ->
//! `delivery_worker`, real HMAC signing in `signing.rs`) at an
//! already-running Maskin instance, proving the two sides interoperate over
//! the real wire -- not just that each side's own mocks agree with
//! themselves.
//!
//! Runs as part of the normal `cargo test` suite (same binary as every
//! other unit test), but is skipped -- not failed -- unless
//! MASKIN_E2E_WEBHOOK_URL and MASKIN_E2E_SECRET are set, so it stays green
//! with no live Maskin instance around.
//!
//! To exercise it for real:
//! 1. `pnpm dev` / `pnpm dev:win` in the maskin repo (Docker Postgres +
//!    SeaweedFS + backend on :3000).
//! 2. Mint a Skjald integration against that instance (POST
//!    `/api/integrations/skjald/connect` then `/complete`) to get a real
//!    `webhook_url` + secret.
//! 3. `MASKIN_E2E_WEBHOOK_URL=<webhook_url> MASKIN_E2E_SECRET=<secret>
//!    cargo test --lib webhooks::live_maskin_e2e -- --nocapture`

#[cfg(test)]
mod tests {
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::test_pool;
    use crate::webhooks::dispatcher::dispatch_transcription_completed_webhook;
    use sqlx::SqlitePool;
    use std::env;
    use std::time::Duration;

    const WEBHOOK_ID: &str = "webhook-e2e-live";

    fn env_config() -> Option<(String, String)> {
        let url = env::var("MASKIN_E2E_WEBHOOK_URL").ok()?;
        let secret = env::var("MASKIN_E2E_SECRET").ok()?;
        Some((url, secret))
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

    async fn insert_transcript(pool: &SqlitePool, id: &str, meeting_id: &str, text: &str) {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, speaker_id, audio_start_time, audio_end_time)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(meeting_id)
        .bind(text)
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(Option::<String>::None)
        .bind(0.0_f64)
        .bind(1.0_f64)
        .execute(pool)
        .await
        .unwrap();
    }

    /// Inserts a webhook row whose `secret` is Maskin's already-activated
    /// integration secret (not the random one `WebhooksRepository::create`
    /// would mint) so the signature this process computes actually verifies
    /// against the live receiver.
    async fn create_webhook_with_secret(pool: &SqlitePool, id: &str, url: &str, secret: &str) {
        let now = chrono::Utc::now();
        sqlx::query(
            "INSERT INTO webhooks (id, url, secret, description, event_types, enabled, payload_mode, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 1, ?, ?, ?)",
        )
        .bind(id)
        .bind(url)
        .bind(secret)
        .bind(Option::<String>::None)
        .bind(serde_json::to_string(&["transcription.completed"]).unwrap())
        .bind("full_content")
        .bind(now)
        .bind(now)
        .execute(pool)
        .await
        .unwrap();
    }

    /// Polls until the Nth (1-indexed) delivery for `webhook_id` reaches a
    /// terminal status, returning all deliveries seen at that point.
    async fn wait_for_nth_terminal_delivery(
        pool: &SqlitePool,
        webhook_id: &str,
        n: usize,
        timeout: Duration,
    ) -> Vec<crate::database::models::WebhookDelivery> {
        let start = std::time::Instant::now();
        loop {
            let (deliveries, _) = WebhookDeliveriesRepository::list(pool, Some(webhook_id), 10, 0)
                .await
                .unwrap();
            let terminal_count = deliveries
                .iter()
                .filter(|d| d.status == "success" || d.status == "failed")
                .count();
            if terminal_count >= n {
                return deliveries;
            }
            if start.elapsed() > timeout {
                panic!(
                    "timed out waiting for delivery #{n} for webhook {webhook_id} to reach a terminal status \
                     (saw {} deliveries, {terminal_count} terminal)",
                    deliveries.len()
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn wait_for_terminal_delivery(pool: &SqlitePool, webhook_id: &str, timeout: Duration) -> crate::database::models::WebhookDelivery {
        wait_for_nth_terminal_delivery(pool, webhook_id, 1, timeout)
            .await
            .into_iter()
            .next()
            .expect("expected at least one delivery")
    }

    #[tokio::test]
    async fn real_signed_dispatch_is_accepted_by_a_live_maskin_instance() {
        let Some((url, secret)) = env_config() else {
            eprintln!(
                "skipping real_signed_dispatch_is_accepted_by_a_live_maskin_instance: \
                 set MASKIN_E2E_WEBHOOK_URL and MASKIN_E2E_SECRET to run"
            );
            return;
        };

        let pool = test_pool().await;
        create_webhook_with_secret(&pool, WEBHOOK_ID, &url, &secret).await;

        let meeting_id = format!("e2e-meeting-{}", uuid::Uuid::new_v4());
        insert_meeting(&pool, &meeting_id, "Live E2E Sync").await;
        insert_transcript(&pool, "t1", &meeting_id, "hello from the real signer").await;

        // diarization_status "unavailable" so this exercises the plain path
        // without needing speaker rows too.
        dispatch_transcription_completed_webhook(&pool, &meeting_id, "unavailable").await;

        let delivery = wait_for_terminal_delivery(&pool, WEBHOOK_ID, Duration::from_secs(10)).await;
        assert_eq!(
            delivery.status, "success",
            "live delivery did not succeed: response_status_code={:?} last_error={:?}",
            delivery.response_status_code, delivery.last_error
        );
        assert_eq!(delivery.response_status_code, Some(200));

        // Printed so the driving shell script can look this meeting up via
        // Maskin's own API as an independent verification path.
        println!("SKJALD_E2E_MEETING_ID={meeting_id}");
    }

    #[tokio::test]
    async fn duplicate_delivery_is_still_accepted_idempotently() {
        let Some((url, secret)) = env_config() else {
            eprintln!(
                "skipping duplicate_delivery_is_still_accepted_idempotently: \
                 set MASKIN_E2E_WEBHOOK_URL and MASKIN_E2E_SECRET to run"
            );
            return;
        };

        let pool = test_pool().await;
        create_webhook_with_secret(&pool, WEBHOOK_ID, &url, &secret).await;

        let meeting_id = format!("e2e-dup-{}", uuid::Uuid::new_v4());
        insert_meeting(&pool, &meeting_id, "Live E2E Duplicate").await;
        insert_transcript(&pool, "t1", &meeting_id, "first delivery").await;

        dispatch_transcription_completed_webhook(&pool, &meeting_id, "unavailable").await;
        let first = wait_for_terminal_delivery(&pool, WEBHOOK_ID, Duration::from_secs(10)).await;
        assert_eq!(first.status, "success");

        // Same meeting_id, second real dispatch -- Maskin's route dedups by
        // its own delivery-id header (a fresh UUID each call), so this
        // exercises the meeting-external-id upsert path (update, not a
        // second insert) rather than the delivery-id dedup path.
        dispatch_transcription_completed_webhook(&pool, &meeting_id, "unavailable").await;
        let deliveries =
            wait_for_nth_terminal_delivery(&pool, WEBHOOK_ID, 2, Duration::from_secs(10)).await;
        assert!(
            deliveries.iter().all(|d| d.status == "success"),
            "expected both live deliveries to succeed: {:?}",
            deliveries
                .iter()
                .map(|d| (&d.status, d.response_status_code))
                .collect::<Vec<_>>()
        );

        println!("SKJALD_E2E_DUP_MEETING_ID={meeting_id}");
    }

    #[tokio::test]
    async fn wrong_secret_is_rejected_by_the_live_signature_check() {
        let Some((url, _secret)) = env_config() else {
            eprintln!(
                "skipping wrong_secret_is_rejected_by_the_live_signature_check: \
                 set MASKIN_E2E_WEBHOOK_URL and MASKIN_E2E_SECRET to run"
            );
            return;
        };

        let pool = test_pool().await;
        create_webhook_with_secret(&pool, "webhook-e2e-wrong-secret", &url, "definitely-not-the-real-secret").await;

        let meeting_id = format!("e2e-badsig-{}", uuid::Uuid::new_v4());
        insert_meeting(&pool, &meeting_id, "Live E2E Bad Signature").await;
        insert_transcript(&pool, "t1", &meeting_id, "should be rejected").await;

        dispatch_transcription_completed_webhook(&pool, &meeting_id, "unavailable").await;

        let delivery = wait_for_terminal_delivery(&pool, "webhook-e2e-wrong-secret", Duration::from_secs(10)).await;
        assert_eq!(delivery.status, "failed");
        assert_eq!(delivery.response_status_code, Some(401));
    }
}
