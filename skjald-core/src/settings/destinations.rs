//! Send to: the places an outcome can go. A destination is a webhook with a name; a switch on the
//! list is the webhook's own `enabled`. This is the Settings side (list, switch, add, remove, rule,
//! test payload); sending an outcome is the sharing workstream's.

use hmac::{Hmac, Mac};
use serde::Serialize;
use sha2::Sha256;
use sqlx::SqlitePool;

use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::webhook::WebhooksRepository;

/// A destination as the Send to list shows it. The signing secret is deliberately absent: it is
/// shown once, on the New webhook form.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub url: String,
    pub send_transcript: bool,
    pub send_consent: bool,
    pub auto_tag: Option<String>,
    pub enabled: bool,
    /// Latest finished attempt; a failure stays until a later send succeeds.
    pub last_result: Option<DestinationResult>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DestinationResult {
    pub ok: bool,
    pub status: String,
    pub response_status_code: Option<i64>,
    pub last_error: Option<String>,
    pub attempt_count: i64,
    pub max_attempts: i64,
    pub at: chrono::DateTime<chrono::Utc>,
}

pub fn to_destination(webhook: Webhook, last: Option<&WebhookDelivery>) -> Destination {
    Destination {
        send_transcript: webhook.send_transcript(),
        name: webhook.name.clone().unwrap_or_else(|| webhook.url.clone()),
        id: webhook.id,
        url: webhook.url,
        send_consent: webhook.send_consent,
        auto_tag: webhook.auto_tag,
        enabled: webhook.enabled,
        last_result: last.map(|d| DestinationResult {
            ok: d.status == "success",
            status: d.status.clone(),
            response_status_code: d.response_status_code,
            last_error: d.last_error.clone(),
            attempt_count: d.attempt_count,
            max_attempts: d.max_attempts,
            at: d.updated_at,
        }),
    }
}

/// The most recent terminal (success/failed) delivery per webhook: what the list shows as each
/// destination's last result. A failure keeps showing until a later delivery succeeds.
async fn latest_result_per_webhook(pool: &SqlitePool) -> Result<Vec<WebhookDelivery>, sqlx::Error> {
    sqlx::query_as::<_, WebhookDelivery>(
        "SELECT d.* FROM webhook_deliveries d
         WHERE d.event_type != 'test.ping'
           AND d.attempt_count > 0
           AND d.updated_at = (
               SELECT MAX(d2.updated_at) FROM webhook_deliveries d2
               WHERE d2.webhook_id = d.webhook_id AND d2.event_type != 'test.ping' AND d2.attempt_count > 0
           )",
    )
    .fetch_all(pool)
    .await
}

/// Oldest first, so "the first destination" (the Send default when a tag has no rule) is the one the
/// user added first.
pub async fn list_destinations(pool: &SqlitePool) -> Result<Vec<Destination>, String> {
    let mut webhooks = WebhooksRepository::list(pool)
        .await
        .map_err(|e| format!("Failed to list destinations: {}", e))?;
    webhooks.reverse();
    let latest = latest_result_per_webhook(pool)
        .await
        .map_err(|e| format!("Failed to load delivery results: {}", e))?;
    Ok(webhooks
        .into_iter()
        .map(|w| {
            let last = latest.iter().find(|d| d.webhook_id == w.id);
            to_destination(w, last)
        })
        .collect())
}

pub async fn toggle_destination(pool: &SqlitePool, id: &str, enabled: bool) -> Result<bool, String> {
    WebhooksRepository::set_enabled(pool, id, enabled)
        .await
        .map_err(|e| format!("Failed to toggle webhook: {}", e))
}

pub async fn delete_destination(pool: &SqlitePool, id: &str) -> Result<bool, String> {
    WebhooksRepository::delete(pool, id)
        .await
        .map_err(|e| format!("Failed to delete webhook: {}", e))
}

/// A fresh signing secret for the New webhook form (shown once, then only ever used to sign).
pub fn generate_secret() -> String {
    WebhooksRepository::generate_secret()
}

pub fn validate_destination_url(url: &str) -> Result<(), String> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| "That URL doesn't look right".to_string())?;
    match parsed.scheme() {
        "https" | "http" => Ok(()),
        _ => Err("Use an http:// or https:// URL".to_string()),
    }
}

pub async fn create_destination(
    pool: &SqlitePool,
    name: &str,
    url: &str,
    secret: &str,
    send_transcript: bool,
    send_consent: bool,
) -> Result<Destination, String> {
    if name.trim().is_empty() {
        return Err("Give the destination a name".to_string());
    }
    validate_destination_url(url)?;
    let webhook = WebhooksRepository::create_destination(
        pool,
        name,
        url.trim(),
        Some(secret).filter(|s| !s.is_empty()),
        send_transcript,
        send_consent,
    )
    .await
    .map_err(|e| format!("Failed to save destination: {}", e))?;
    Ok(to_destination(webhook, None))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DestinationTestResult {
    pub ok: bool,
    pub status_code: Option<u16>,
    pub status_text: Option<String>,
    pub elapsed_ms: u128,
    pub error: Option<String>,
    /// Why the endpoint refused, in its own words, when it said (the message in an error
    /// response's body). Only set for a non-2xx answer.
    pub detail: Option<String>,
}

/// The start of an error response's body, capped so a test send never pulls a whole page.
async fn read_error_body(response: &mut reqwest::Response) -> String {
    use crate::settings::response_detail::MAX_BODY_BYTES;
    let mut buf: Vec<u8> = Vec::new();
    while buf.len() < MAX_BODY_BYTES {
        match response.chunk().await {
            Ok(Some(chunk)) => buf.extend_from_slice(&chunk),
            _ => break,
        }
    }
    buf.truncate(MAX_BODY_BYTES);
    String::from_utf8_lossy(&buf).into_owned()
}

type HmacSha256 = Hmac<Sha256>;

/// Signs `"{timestamp}.{body}"` with HMAC-SHA256 keyed by the webhook's secret, following the
/// GitHub/Stripe convention (the Tauri app's `webhooks::signing::sign_payload`, byte for byte).
pub fn sign_payload(secret: &str, timestamp: i64, body: &str) -> String {
    let signed_string = format!("{}.{}", timestamp, body);
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any size");
    mac.update(signed_string.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

/// "Send a test payload": one signed POST of a sample outcome to an endpoint that may not be saved
/// yet, using the form's secret. Not retried and not written to the delivery log;
/// `X-Skjald-Event: test.ping`.
pub async fn test_destination(
    url: &str,
    secret: &str,
    send_transcript: bool,
    send_consent: bool,
    app_version: &str,
) -> Result<DestinationTestResult, String> {
    validate_destination_url(url)?;
    let body = serde_json::to_string(&sample_outcome_payload(send_transcript, send_consent, app_version))
        .map_err(|e| format!("Failed to build the sample payload: {}", e))?;
    let timestamp = chrono::Utc::now().timestamp();
    let signature = sign_payload(secret, timestamp, &body);

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    let result = client
        .post(url.trim())
        .header("Content-Type", "application/json")
        .header("X-Skjald-Event", "test.ping")
        .header("X-Skjald-Delivery-Id", format!("test-{}", uuid::Uuid::new_v4()))
        .header("X-Skjald-Timestamp", timestamp.to_string())
        .header("X-Skjald-Signature", signature)
        .body(body)
        .send()
        .await;
    let elapsed_ms = started.elapsed().as_millis();

    Ok(match result {
        Ok(mut response) => {
            let status = response.status();
            let detail = if status.is_success() {
                None
            } else {
                crate::settings::response_detail::error_detail(&read_error_body(&mut response).await)
            };
            DestinationTestResult {
                ok: status.is_success(),
                status_code: Some(status.as_u16()),
                status_text: status.canonical_reason().map(str::to_owned),
                elapsed_ms,
                error: None,
                detail,
            }
        }
        Err(e) => DestinationTestResult {
            ok: false,
            status_code: None,
            status_text: None,
            elapsed_ms,
            error: Some(e.to_string()),
            detail: None,
        },
    })
}

/// A sample in the outcome payload's shape, marked `test: true`, with no real session.
pub fn sample_outcome_payload(send_transcript: bool, send_consent: bool, app_version: &str) -> serde_json::Value {
    let now = chrono::Utc::now().to_rfc3339();
    let mut v = serde_json::json!({
        "test": true,
        "session": {
            "id": "sample",
            "title": "Sample session",
            "startedAt": now,
            "duration": 2880.0,
            "languages": ["da", "en"],
            "tag": null
        },
        "outcome": {
            "summary": "A sample outcome from Skjald. No real session was sent.",
            "decisions": ["This is a sample decision."],
            "actions": ["This is a sample action."],
            "notes": []
        },
        "device": { "model": "sample", "appVersion": app_version },
        "sentAt": now
    });
    if send_transcript {
        v["transcript"] = serde_json::json!([
            { "t": 0.0, "speaker": "Speaker A", "text": "This is a sample line.", "edited": false }
        ]);
    }
    // Consent records are left out of the sample, as real payloads leave them out when absent.
    let _ = send_consent;
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[test]
    fn matches_independently_computed_hmac_sha256_vector() {
        assert_eq!(
            sign_payload("secret", 1700000000, "hello"),
            "sha256=47b1df0ab12338b2685470b0d2b37033add7c3b2bc8172f313e77413f1bb78c8"
        );
    }

    #[test]
    fn only_http_and_https_urls_are_accepted() {
        assert!(validate_destination_url("https://hooks.example.com/x").is_ok());
        assert!(validate_destination_url(" http://localhost:8080 ").is_ok());
        assert!(validate_destination_url("ftp://example.com").is_err());
        assert!(validate_destination_url("not a url").is_err());
        assert!(validate_destination_url("").is_err());
    }

    #[tokio::test]
    async fn a_destination_is_created_listed_switched_and_deleted() {
        let pool = test_pool().await;
        assert!(list_destinations(&pool).await.unwrap().is_empty());

        assert!(create_destination(&pool, "  ", "https://a.example", "s", false, true).await.is_err());
        assert!(create_destination(&pool, "A", "nope", "s", false, true).await.is_err());

        let a = create_destination(&pool, "Zapier", "https://a.example/hook", &generate_secret(), false, true).await.unwrap();
        let b = create_destination(&pool, "Maskin", "https://b.example/hook", &generate_secret(), true, true).await.unwrap();
        assert!(a.enabled && !a.send_transcript && b.send_transcript);

        let list = list_destinations(&pool).await.unwrap();
        assert_eq!(list.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Zapier", "Maskin"], "oldest first");
        assert!(list.iter().all(|d| d.last_result.is_none()));

        assert!(toggle_destination(&pool, &a.id, false).await.unwrap());
        assert!(!list_destinations(&pool).await.unwrap()[0].enabled);

        assert!(delete_destination(&pool, &a.id).await.unwrap());
        assert_eq!(list_destinations(&pool).await.unwrap().len(), 1);
    }

    #[test]
    fn the_sample_payload_carries_the_transcript_only_when_asked() {
        assert!(sample_outcome_payload(false, true, "1").get("transcript").is_none());
        assert!(sample_outcome_payload(true, true, "1").get("transcript").is_some());
    }
}
