use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use super::signing::sign_payload;
use chrono::{Duration as ChronoDuration, Utc};
use log::{error, info, warn};
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// First retry delay; each later one doubles, up to `RETRY_CEILING_SECS`.
const RETRY_BASE_SECS: i64 = 60;
/// Backoff ceiling: once reached, retries continue every 30 minutes.
const RETRY_CEILING_SECS: i64 = 30 * 60;
/// A delivery keeps retrying for at most this long after it was created, even
/// if it still has attempts left (`max_attempts`, 48 by default). After that it
/// is marked `failed` and waits for the user ("Retry now").
const RETRY_WINDOW_SECS: i64 = 24 * 60 * 60;

/// Delay before the retry that follows attempt number `attempt_count`
/// (1-based): 1m, 2m, 4m, 8m, 16m, then 30m.
fn retry_delay_secs(attempt_count: i64) -> i64 {
    let doublings = (attempt_count - 1).clamp(0, 16) as u32;
    (RETRY_BASE_SECS << doublings).min(RETRY_CEILING_SECS)
}

/// Shorter than the 300s timeout used for local LLM calls (`summary/llm_client.rs`)
/// since this client calls untrusted third-party endpoints and must not let a
/// slow receiver pin down a tokio worker for long.
static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .expect("Failed to build webhook HTTP client")
});

/// Spawns a single delivery attempt. Never awaited by callers — dispatch is
/// fire-and-forget relative to whatever triggered the event.
pub fn spawn_attempt(pool: SqlitePool, webhook: Webhook, delivery: WebhookDelivery) {
    tokio::spawn(async move {
        attempt_delivery(&pool, &webhook, delivery).await;
    });
}

/// Returns a boxed future (rather than `async fn`) because this mutually
/// recurses with `schedule_retry_or_fail`, which spawns a new call back into
/// this function for the next retry — without boxing, the compiler cannot
/// resolve a finite `Send` type for that self-referential chain.
fn attempt_delivery<'a>(
    pool: &'a SqlitePool,
    webhook: &'a Webhook,
    delivery: WebhookDelivery,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        // A manual "Retry now" and a scheduled retry can both be in flight for
        // the same delivery. Whichever runs second sees the row has moved on
        // (no longer pending, or a higher attempt count) and stands down.
        match WebhookDeliveriesRepository::get(pool, &delivery.id).await {
            Ok(Some(current))
                if current.status == "pending" && current.attempt_count == delivery.attempt_count => {}
            Ok(_) => return,
            Err(e) => {
                error!("Failed to reload webhook delivery {}: {}", delivery.id, e);
                return;
            }
        }

        let attempt_count = delivery.attempt_count + 1;
        let timestamp = Utc::now().timestamp();
        let signature = sign_payload(&webhook.secret, timestamp, &delivery.payload);

        let result = HTTP_CLIENT
            .post(&webhook.url)
            .header("Content-Type", "application/json")
            .header("X-Skjald-Event", delivery.event_type.as_str())
            .header("X-Skjald-Delivery-Id", delivery.id.as_str())
            .header("X-Skjald-Timestamp", timestamp.to_string())
            .header("X-Skjald-Signature", signature)
            .body(delivery.payload.clone())
            .send()
            .await;

        match result {
            Ok(response) => {
                let status = response.status();
                let status_code = status.as_u16() as i64;
                let body_snippet: String = response
                    .text()
                    .await
                    .unwrap_or_default()
                    .chars()
                    .take(500)
                    .collect();

                if status.is_success() {
                    info!(
                        "Webhook delivery {} to {} succeeded ({})",
                        delivery.id, webhook.url, status_code
                    );
                    let _ = WebhookDeliveriesRepository::record_attempt(
                        pool,
                        &delivery.id,
                        "success",
                        attempt_count,
                        None,
                        None,
                        Some(status_code),
                        Some(&body_snippet),
                    )
                    .await;
                } else {
                    let error_msg = format!("Non-success response: {}", status_code);
                    warn!(
                        "Webhook delivery {} to {} failed: {}",
                        delivery.id, webhook.url, error_msg
                    );
                    schedule_retry_or_fail(
                        pool,
                        webhook,
                        delivery,
                        attempt_count,
                        Some(status_code),
                        Some(&body_snippet),
                        &error_msg,
                        is_retryable_status(status.as_u16()),
                    )
                    .await;
                }
            }
            Err(e) => {
                let error_msg = e.to_string();
                warn!(
                    "Webhook delivery {} to {} errored: {}",
                    delivery.id, webhook.url, error_msg
                );
                // Network-level errors (timeout, DNS, connection refused) are always
                // transient — there is no status code to classify.
                schedule_retry_or_fail(
                    pool, webhook, delivery, attempt_count, None, None, &error_msg, true,
                )
                .await;
            }
        }
    })
}

/// 5xx and 429 (rate limited) are treated as transient and retried. Any other
/// 4xx (bad URL, revoked auth, malformed request, gone, etc.) is a terminal
/// client error — the request is well-formed and delivered, but the receiver
/// has rejected it in a way retrying an unchanged payload won't fix.
fn is_retryable_status(status_code: u16) -> bool {
    status_code == 429 || status_code >= 500
}

#[allow(clippy::too_many_arguments)]
async fn schedule_retry_or_fail(
    pool: &SqlitePool,
    webhook: &Webhook,
    mut delivery: WebhookDelivery,
    attempt_count: i64,
    status_code: Option<i64>,
    body_snippet: Option<&str>,
    error_msg: &str,
    retryable: bool,
) {
    let delay_secs = retry_delay_secs(attempt_count);
    let next_retry_at = Utc::now() + ChronoDuration::seconds(delay_secs);
    let within_window =
        next_retry_at <= delivery.created_at + ChronoDuration::seconds(RETRY_WINDOW_SECS);

    if retryable && attempt_count < delivery.max_attempts && within_window {

        let _ = WebhookDeliveriesRepository::record_attempt(
            pool,
            &delivery.id,
            "pending",
            attempt_count,
            Some(next_retry_at),
            Some(error_msg),
            status_code,
            body_snippet,
        )
        .await;

        delivery.attempt_count = attempt_count;
        let pool = pool.clone();
        let webhook = webhook.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(delay_secs.max(0) as u64)).await;
            attempt_delivery(&pool, &webhook, delivery).await;
        });
    } else {
        if retryable {
            error!(
                "Webhook delivery {} to {} permanently failed after {} attempts: {}",
                delivery.id, webhook.url, attempt_count, error_msg
            );
        } else {
            error!(
                "Webhook delivery {} to {} failed with a non-retryable response, giving up after {} attempt(s): {}",
                delivery.id, webhook.url, attempt_count, error_msg
            );
        }
        let _ = WebhookDeliveriesRepository::record_attempt(
            pool,
            &delivery.id,
            "failed",
            attempt_count,
            None,
            Some(error_msg),
            status_code,
            body_snippet,
        )
        .await;
    }
}

/// "Retry now": attempts a delivery immediately, whether it is waiting for a
/// scheduled retry (`pending`) or has given up (`failed`, which resets it to
/// pending first). Returns false if the delivery already succeeded.
pub async fn retry_now(pool: &SqlitePool, delivery_id: &str) -> Result<bool, String> {
    let delivery = WebhookDeliveriesRepository::get(pool, delivery_id)
        .await
        .map_err(|e| format!("Failed to load delivery: {}", e))?
        .ok_or_else(|| "Delivery not found".to_string())?;

    match delivery.status.as_str() {
        "pending" => {}
        "failed" => {
            WebhookDeliveriesRepository::reset_for_manual_retry(pool, delivery_id)
                .await
                .map_err(|e| format!("Failed to reset delivery for retry: {}", e))?;
        }
        _ => return Ok(false),
    }

    let webhook = WebhooksRepository::get(pool, &delivery.webhook_id)
        .await
        .map_err(|e| format!("Failed to load webhook: {}", e))?
        .ok_or_else(|| "Webhook for this delivery no longer exists".to_string())?;

    spawn_attempt(pool.clone(), webhook, delivery);
    Ok(true)
}

/// Crash-safe resume: at startup, re-schedules any delivery left in `pending`
/// status (the app may have closed mid retry-wait), waiting out whatever is
/// left of its persisted `next_retry_at`, or retrying immediately if that time
/// has already passed.
pub async fn resume_pending_deliveries(pool: SqlitePool) {
    let deliveries = match WebhookDeliveriesRepository::find_due_for_retry(&pool).await {
        Ok(deliveries) => deliveries,
        Err(e) => {
            error!(
                "Failed to load pending webhook deliveries on startup: {}",
                e
            );
            return;
        }
    };

    if deliveries.is_empty() {
        return;
    }

    info!(
        "Resuming {} pending webhook delivery(ies) after startup",
        deliveries.len()
    );

    for delivery in deliveries {
        let webhook = match WebhooksRepository::get(&pool, &delivery.webhook_id).await {
            Ok(Some(webhook)) => webhook,
            Ok(None) => continue, // webhook was deleted since this delivery was queued
            Err(e) => {
                error!(
                    "Failed to load webhook {} for resumed delivery: {}",
                    delivery.webhook_id, e
                );
                continue;
            }
        };

        let wait_secs = delivery
            .next_retry_at
            .map(|t| (t - Utc::now()).num_seconds().max(0))
            .unwrap_or(0) as u64;

        let pool = pool.clone();
        tokio::spawn(async move {
            if wait_secs > 0 {
                tokio::time::sleep(Duration::from_secs(wait_secs)).await;
            }
            attempt_delivery(&pool, &webhook, delivery).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::models::WebhookDelivery;
    use crate::sharing::test_receiver::TestReceiver;
    use crate::test_support::test_pool;

    #[test]
    fn classifies_retryable_status_codes() {
        assert!(is_retryable_status(429));
        assert!(is_retryable_status(500));
        assert!(is_retryable_status(503));
        assert!(!is_retryable_status(400));
        assert!(!is_retryable_status(401));
        assert!(!is_retryable_status(404));
    }

    async fn create_webhook_and_delivery(
        pool: &SqlitePool,
        url: &str,
        payload_mode: &str,
        payload: &str,
    ) -> (Webhook, WebhookDelivery) {
        let webhook = WebhooksRepository::create(
            pool,
            url,
            None,
            &["test.ping".to_string()],
            payload_mode,
        )
        .await
        .unwrap();
        let delivery = WebhookDeliveriesRepository::create_pending(
            pool,
            &webhook.id,
            "test.ping",
            payload,
            payload_mode,
        )
        .await
        .unwrap();
        (webhook, delivery)
    }

    async fn wait_for_status(
        pool: &SqlitePool,
        delivery_id: &str,
        status: &str,
        timeout: Duration,
    ) -> WebhookDelivery {
        let start = std::time::Instant::now();
        loop {
            let delivery = WebhookDeliveriesRepository::get(pool, delivery_id)
                .await
                .unwrap()
                .unwrap();
            if delivery.status == status {
                return delivery;
            }
            if start.elapsed() > timeout {
                panic!(
                    "timed out waiting for delivery {delivery_id} to reach status '{status}', last seen '{}'",
                    delivery.status
                );
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    #[tokio::test]
    async fn successful_delivery_is_signed_correctly_and_marked_success() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"message":"hi"}"#).await;

        spawn_attempt(pool.clone(), webhook.clone(), delivery.clone());
        receiver.wait_for(1, Duration::from_secs(2)).await;

        let captured = receiver.captured();
        assert_eq!(captured.len(), 1);
        let req = &captured[0];

        assert_eq!(req.headers.get("x-skjald-event").unwrap(), "test.ping");
        assert_eq!(
            req.headers.get("x-skjald-delivery-id").unwrap(),
            delivery.id.as_str()
        );
        assert_eq!(req.body, delivery.payload);

        let timestamp: i64 = req
            .headers
            .get("x-skjald-timestamp")
            .unwrap()
            .to_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!((chrono::Utc::now().timestamp() - timestamp).abs() < 10);

        let signature = req.headers.get("x-skjald-signature").unwrap().to_str().unwrap();
        assert_eq!(signature, sign_payload(&webhook.secret, timestamp, &req.body));

        let updated = wait_for_status(&pool, &delivery.id, "success", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, 1);
        assert_eq!(updated.response_status_code, Some(200));
        assert!(updated.delivered_at.is_some());
    }

    #[tokio::test]
    async fn metadata_only_payload_never_reaches_the_wire_with_full_content() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        // Mirrors what `WebhookEvent::to_json` already redacted before this
        // delivery row was created — proves the wire body is exactly the
        // persisted (redacted) payload, with nothing re-added in transit.
        let payload = serde_json::json!({
            "meeting_id": "m1",
            "meeting_title": "t",
            "segment_count": 1
        })
        .to_string();
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", &payload).await;

        spawn_attempt(pool.clone(), webhook, delivery);
        receiver.wait_for(1, Duration::from_secs(2)).await;

        assert!(!receiver.captured()[0].body.contains("transcript_text"));
    }

    #[tokio::test]
    async fn non_retryable_status_fails_immediately_without_scheduling_a_retry() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        receiver.set_status(400);
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        spawn_attempt(pool.clone(), webhook, delivery.clone());

        let updated = wait_for_status(&pool, &delivery.id, "failed", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, 1);
        assert_eq!(updated.response_status_code, Some(400));
        assert!(updated.next_retry_at.is_none());
    }

    #[tokio::test]
    async fn retryable_status_schedules_a_pending_retry_with_backoff() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        receiver.set_status(500);
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        spawn_attempt(pool.clone(), webhook, delivery.clone());

        // The retry itself won't fire for another ~60s (retry_delay_secs(1)),
        // well outside this test's window — just wait for the first attempt to
        // be recorded as a scheduled (still-pending) retry.
        let start = std::time::Instant::now();
        let updated = loop {
            let d = WebhookDeliveriesRepository::get(&pool, &delivery.id)
                .await
                .unwrap()
                .unwrap();
            if d.attempt_count >= 1 {
                break d;
            }
            if start.elapsed() > Duration::from_secs(2) {
                panic!("timed out waiting for the first delivery attempt to be recorded");
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };

        assert_eq!(updated.status, "pending");
        assert_eq!(updated.response_status_code, Some(500));
        let next_retry = updated.next_retry_at.expect("a retry should be scheduled");
        let delay = (next_retry - chrono::Utc::now()).num_seconds();
        assert!((45..=65).contains(&delay), "expected ~60s retry delay, got {delay}s");
    }

    #[test]
    fn backoff_doubles_to_a_thirty_minute_ceiling() {
        let delays: Vec<i64> = (1..=8).map(retry_delay_secs).collect();
        assert_eq!(delays, vec![60, 120, 240, 480, 960, 1800, 1800, 1800]);
    }

    #[test]
    fn forty_eight_attempts_fit_inside_the_twenty_four_hour_window() {
        // Retries follow attempts 1..=47; the 48th attempt must land inside 24 h.
        let total: i64 = (1..crate::database::repositories::webhook_delivery::MAX_ATTEMPTS)
            .map(retry_delay_secs)
            .sum();
        assert!(total <= RETRY_WINDOW_SECS, "48 attempts take {total}s");
        assert!(total > RETRY_WINDOW_SECS * 3 / 4, "retries should span most of the day, got {total}s");
    }

    #[tokio::test]
    async fn gives_up_once_the_next_retry_would_fall_outside_twenty_four_hours() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        receiver.set_status(503);
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        sqlx::query("UPDATE webhook_deliveries SET created_at = ? WHERE id = ?")
            .bind(chrono::Utc::now() - chrono::Duration::hours(24))
            .bind(&delivery.id)
            .execute(&pool)
            .await
            .unwrap();
        let mut aged = WebhookDeliveriesRepository::get(&pool, &delivery.id).await.unwrap().unwrap();
        aged.attempt_count = 0;

        spawn_attempt(pool.clone(), webhook, aged);

        let updated = wait_for_status(&pool, &delivery.id, "failed", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, 1);
        assert!(updated.max_attempts > 1, "it had attempts left; the window ended it");
    }

    #[tokio::test]
    async fn a_superseded_attempt_stands_down() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        // Someone else (a manual retry) already made attempt 1.
        WebhookDeliveriesRepository::record_attempt(&pool, &delivery.id, "pending", 1, None, None, Some(503), None)
            .await
            .unwrap();

        // The stale copy still thinks it's about to make attempt 1.
        attempt_delivery(&pool, &webhook, delivery.clone()).await;

        assert!(receiver.captured().is_empty());
        let row = WebhookDeliveriesRepository::get(&pool, &delivery.id).await.unwrap().unwrap();
        assert_eq!(row.attempt_count, 1);
    }

    #[tokio::test]
    async fn retry_now_sends_a_delivery_that_is_waiting_for_its_next_retry() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        let (_webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;
        WebhookDeliveriesRepository::record_attempt(
            &pool,
            &delivery.id,
            "pending",
            1,
            Some(chrono::Utc::now() + chrono::Duration::minutes(10)),
            Some("502"),
            Some(502),
            None,
        )
        .await
        .unwrap();

        assert!(retry_now(&pool, &delivery.id).await.unwrap());

        let updated = wait_for_status(&pool, &delivery.id, "success", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, 2);
    }

    #[tokio::test]
    async fn terminally_fails_after_exhausting_all_retry_attempts() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        receiver.set_status(500);
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        // Attempt count is already at max_attempts - 1 (i.e. this is the last
        // allowed attempt), so a failure here should give up rather than
        // schedule attempt #6.
        let mut exhausted = delivery.clone();
        exhausted.attempt_count = delivery.max_attempts - 1;
        WebhookDeliveriesRepository::record_attempt(
            &pool,
            &delivery.id,
            "pending",
            exhausted.attempt_count,
            None,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        spawn_attempt(pool.clone(), webhook, exhausted);

        let updated = wait_for_status(&pool, &delivery.id, "failed", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, delivery.max_attempts);
        assert!(updated.next_retry_at.is_none());
    }

    #[tokio::test]
    async fn resume_pending_deliveries_retries_deliveries_whose_wait_has_elapsed() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        let (webhook, delivery) =
            create_webhook_and_delivery(&pool, &receiver.url, "metadata_only", r#"{"a":1}"#).await;

        // Simulate a delivery left "pending" from a previous run whose
        // scheduled retry time has already passed.
        WebhookDeliveriesRepository::record_attempt(
            &pool,
            &delivery.id,
            "pending",
            1,
            Some(chrono::Utc::now() - chrono::Duration::seconds(5)),
            Some("previous failure"),
            Some(500),
            None,
        )
        .await
        .unwrap();

        let _ = webhook; // resume_pending_deliveries reloads the webhook itself

        resume_pending_deliveries(pool.clone()).await;

        receiver.wait_for(1, Duration::from_secs(2)).await;
        let updated = wait_for_status(&pool, &delivery.id, "success", Duration::from_secs(2)).await;
        assert_eq!(updated.attempt_count, 2);
    }

    #[tokio::test]
    async fn resume_pending_deliveries_does_nothing_when_none_are_pending() {
        let pool = test_pool().await;
        // Just proves this doesn't panic when there's nothing to resume.
        resume_pending_deliveries(pool).await;
    }
}
