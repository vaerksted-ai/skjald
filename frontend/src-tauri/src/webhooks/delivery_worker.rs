use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::webhooks::signing::sign_payload;
use chrono::{Duration as ChronoDuration, Utc};
use log::{error, warn};
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;
use tracing::info;

/// Delay before each retry, indexed by `attempt_count - 1` at the moment a retry
/// is scheduled: +1m, +5m, +30m, +2h. Combined with the default `max_attempts`
/// of 5, this yields 1 immediate attempt + 4 retries before a delivery is marked
/// terminally `failed`.
const RETRY_SCHEDULE_SECS: [i64; 4] = [60, 300, 1800, 7200];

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
    let retry_index = (attempt_count - 1) as usize;

    if retryable && attempt_count < delivery.max_attempts && retry_index < RETRY_SCHEDULE_SECS.len() {
        let delay_secs = RETRY_SCHEDULE_SECS[retry_index];
        let next_retry_at = Utc::now() + ChronoDuration::seconds(delay_secs);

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
