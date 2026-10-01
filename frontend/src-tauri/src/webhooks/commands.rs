use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::state::AppState;
use crate::webhooks::events::WebhookEvent;
use crate::webhooks::response_detail;
use log::info;
use serde::Serialize;
use tauri::State;

#[derive(Serialize)]
pub struct PaginatedDeliveries {
    pub deliveries: Vec<WebhookDelivery>,
    pub total: i64,
}

#[tauri::command]
pub async fn api_create_webhook(
    state: State<'_, AppState>,
    url: String,
    description: Option<String>,
    event_types: Vec<String>,
    payload_mode: String,
) -> Result<Webhook, String> {
    if url.trim().is_empty() {
        return Err("Webhook URL cannot be empty".to_string());
    }
    if event_types.is_empty() {
        return Err("At least one event type must be selected".to_string());
    }

    let pool = state.db_manager.pool();
    WebhooksRepository::create(
        pool,
        &url,
        description.as_deref(),
        &event_types,
        &payload_mode,
    )
    .await
    .map_err(|e| format!("Failed to create webhook: {}", e))
}

#[tauri::command]
pub async fn api_list_webhooks(state: State<'_, AppState>) -> Result<Vec<Webhook>, String> {
    let pool = state.db_manager.pool();
    WebhooksRepository::list(pool)
        .await
        .map_err(|e| format!("Failed to list webhooks: {}", e))
}

#[tauri::command]
pub async fn api_update_webhook(
    state: State<'_, AppState>,
    id: String,
    url: String,
    description: Option<String>,
    event_types: Vec<String>,
    payload_mode: String,
) -> Result<bool, String> {
    if url.trim().is_empty() {
        return Err("Webhook URL cannot be empty".to_string());
    }
    if event_types.is_empty() {
        return Err("At least one event type must be selected".to_string());
    }

    let pool = state.db_manager.pool();
    WebhooksRepository::update(
        pool,
        &id,
        &url,
        description.as_deref(),
        &event_types,
        &payload_mode,
    )
    .await
    .map_err(|e| format!("Failed to update webhook: {}", e))
}

#[tauri::command]
pub async fn api_delete_webhook(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let pool = state.db_manager.pool();
    WebhooksRepository::delete(pool, &id)
        .await
        .map_err(|e| format!("Failed to delete webhook: {}", e))
}

#[tauri::command]
pub async fn api_toggle_webhook(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<bool, String> {
    let pool = state.db_manager.pool();
    WebhooksRepository::set_enabled(pool, &id, enabled)
        .await
        .map_err(|e| format!("Failed to toggle webhook: {}", e))
}

/// Returns the new secret in plaintext exactly once; it is only ever stored as-is
/// (not hashed) since the app itself needs it to sign outgoing requests.
#[tauri::command]
pub async fn api_regenerate_webhook_secret(
    state: State<'_, AppState>,
    id: String,
) -> Result<String, String> {
    let pool = state.db_manager.pool();
    WebhooksRepository::regenerate_secret(pool, &id)
        .await
        .map_err(|e| format!("Failed to regenerate webhook secret: {}", e))?
        .ok_or_else(|| "Webhook not found".to_string())
}

#[tauri::command]
pub async fn api_send_test_webhook_ping(
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let pool = state.db_manager.pool();
    let webhook = WebhooksRepository::get(pool, &id)
        .await
        .map_err(|e| format!("Failed to load webhook: {}", e))?
        .ok_or_else(|| "Webhook not found".to_string())?;

    info!("Sending test ping to webhook {}", webhook.id);

    let event = WebhookEvent::TestPing(serde_json::json!({
        "message": "This is a test event from Skjald",
        "sent_at": chrono::Utc::now(),
    }));

    let payload_value = event.to_json(&webhook.payload_mode);
    let payload_str = serde_json::to_string(&payload_value)
        .map_err(|e| format!("Failed to serialize test payload: {}", e))?;

    let delivery = WebhookDeliveriesRepository::create_pending(
        pool,
        &webhook.id,
        event.event_type(),
        &payload_str,
        &webhook.payload_mode,
    )
    .await
    .map_err(|e| format!("Failed to create test delivery: {}", e))?;

    crate::webhooks::delivery_worker::spawn_attempt(pool.clone(), webhook, delivery);

    Ok(())
}

#[tauri::command]
pub async fn api_list_webhook_deliveries(
    state: State<'_, AppState>,
    webhook_id: Option<String>,
    limit: i64,
    offset: i64,
) -> Result<PaginatedDeliveries, String> {
    let pool = state.db_manager.pool();
    let (deliveries, total) =
        WebhookDeliveriesRepository::list(pool, webhook_id.as_deref(), limit, offset)
            .await
            .map_err(|e| format!("Failed to list webhook deliveries: {}", e))?;

    Ok(PaginatedDeliveries { deliveries, total })
}

#[tauri::command]
pub async fn api_retry_webhook_delivery(
    state: State<'_, AppState>,
    delivery_id: String,
) -> Result<bool, String> {
    crate::webhooks::delivery_worker::retry_now(state.db_manager.pool(), &delivery_id).await
}

/// Spawned once at startup (see `lib.rs`), guarded on `AppState` being managed
/// (it isn't yet on a first launch that hasn't completed onboarding).
pub fn spawn_startup_resume(pool: sqlx::SqlitePool) {
    tauri::async_runtime::spawn(async move {
        crate::webhooks::delivery_worker::resume_pending_deliveries(pool).await;
    });
}

// ---------------------------------------------------------------------------
// Skjald v2 destinations: named webhooks with an optional per-tag rule.
// ---------------------------------------------------------------------------

/// A destination as the Destinations list shows it. The signing secret is
/// deliberately absent: it is shown once, on the New webhook form.
#[derive(Serialize)]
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

#[derive(Serialize)]
pub struct DestinationResult {
    pub ok: bool,
    pub status: String,
    pub response_status_code: Option<i64>,
    pub last_error: Option<String>,
    pub attempt_count: i64,
    pub max_attempts: i64,
    pub at: chrono::DateTime<chrono::Utc>,
}

fn to_destination(webhook: Webhook, last: Option<&WebhookDelivery>) -> Destination {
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

/// Oldest first, so "the first destination" (the Send default when a tag has
/// no rule) is the one the user added first.
#[tauri::command]
pub async fn api_list_destinations(state: State<'_, AppState>) -> Result<Vec<Destination>, String> {
    let pool = state.db_manager.pool();
    let mut webhooks = WebhooksRepository::list(pool)
        .await
        .map_err(|e| format!("Failed to list destinations: {}", e))?;
    webhooks.reverse();
    let latest = WebhookDeliveriesRepository::latest_result_per_webhook(pool)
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

/// A fresh signing secret for the New webhook form (shown once, then only
/// ever used to sign).
#[tauri::command]
pub fn api_generate_webhook_secret() -> String {
    WebhooksRepository::generate_secret()
}

fn validate_destination_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|_| "That URL doesn't look right".to_string())?;
    match parsed.scheme() {
        "https" | "http" => Ok(()),
        _ => Err("Use an http:// or https:// URL".to_string()),
    }
}

#[tauri::command]
pub async fn api_create_destination(
    state: State<'_, AppState>,
    name: String,
    url: String,
    secret: String,
    send_transcript: bool,
    send_consent: bool,
) -> Result<Destination, String> {
    if name.trim().is_empty() {
        return Err("Give the destination a name".to_string());
    }
    validate_destination_url(&url)?;
    let webhook = WebhooksRepository::create_destination(
        state.db_manager.pool(),
        &name,
        url.trim(),
        Some(secret.as_str()).filter(|s| !s.is_empty()),
        send_transcript,
        send_consent,
    )
    .await
    .map_err(|e| format!("Failed to save destination: {}", e))?;
    Ok(to_destination(webhook, None))
}

#[tauri::command]
pub async fn api_update_destination(
    state: State<'_, AppState>,
    id: String,
    name: String,
    url: String,
    send_transcript: bool,
    send_consent: bool,
) -> Result<bool, String> {
    validate_destination_url(&url)?;
    WebhooksRepository::update_destination(state.db_manager.pool(), &id, &name, url.trim(), send_transcript, send_consent)
        .await
        .map_err(|e| format!("Failed to update destination: {}", e))
}

/// Sets which tag this destination sends for automatically (`null` = "Ask
/// each time"). A tag another destination held moves here.
#[tauri::command]
pub async fn api_set_destination_rule(
    state: State<'_, AppState>,
    id: String,
    tag: Option<String>,
) -> Result<Option<String>, String> {
    let webhook = WebhooksRepository::set_auto_tag(state.db_manager.pool(), &id, tag.as_deref())
        .await
        .map_err(|e| format!("Failed to set the rule: {}", e))?
        .ok_or_else(|| "Destination not found".to_string())?;
    Ok(webhook.auto_tag)
}

#[derive(Serialize)]
pub struct DestinationTestResult {
    pub ok: bool,
    pub status_code: Option<u16>,
    pub status_text: Option<String>,
    pub elapsed_ms: u128,
    pub error: Option<String>,
    /// Why the endpoint refused, in its own words, when it said (the message
    /// in an error response's body). Only set for a non-2xx answer.
    pub detail: Option<String>,
}

/// The start of an error response's body, capped so a test send never pulls
/// a whole page.
async fn read_error_body(response: &mut reqwest::Response) -> String {
    let mut buf: Vec<u8> = Vec::new();
    while buf.len() < response_detail::MAX_BODY_BYTES {
        match response.chunk().await {
            Ok(Some(chunk)) => buf.extend_from_slice(&chunk),
            _ => break,
        }
    }
    buf.truncate(response_detail::MAX_BODY_BYTES);
    String::from_utf8_lossy(&buf).into_owned()
}

/// "Send a test payload": one signed POST of a sample outcome to an endpoint
/// that may not be saved yet, using the form's secret. Not retried and not
/// written to the delivery log; `X-Skjald-Event: test.ping`.
#[tauri::command]
pub async fn api_test_destination(
    url: String,
    secret: String,
    send_transcript: bool,
    send_consent: bool,
) -> Result<DestinationTestResult, String> {
    validate_destination_url(&url)?;
    let body = serde_json::to_string(&sample_outcome_payload(send_transcript, send_consent))
        .map_err(|e| format!("Failed to build the sample payload: {}", e))?;
    let timestamp = chrono::Utc::now().timestamp();
    let signature = crate::webhooks::signing::sign_payload(&secret, timestamp, &body);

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
                response_detail::error_detail(&read_error_body(&mut response).await)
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
fn sample_outcome_payload(send_transcript: bool, send_consent: bool) -> serde_json::Value {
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
        "device": { "model": "sample", "appVersion": env!("CARGO_PKG_VERSION") },
        "sentAt": now
    });
    if send_transcript {
        v["transcript"] = serde_json::json!([
            { "t": 0.0, "speaker": "Speaker A", "text": "This is a sample line.", "edited": false }
        ]);
    }
    // Consent records don't exist until the consent card ships (step 3);
    // the sample leaves the field out, as real payloads do until then.
    let _ = send_consent;
    v
}
