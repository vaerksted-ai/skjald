use crate::database::models::{Webhook, WebhookDelivery};
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::state::AppState;
use crate::webhooks::events::WebhookEvent;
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

// The destination types, the list, the create and the test payload live in
// `skjald_core::settings::destinations` (shared with the native app); these are the commands.
pub use skjald_core::settings::destinations::{Destination, DestinationResult, DestinationTestResult};
use skjald_core::settings::destinations as core_destinations;

/// Oldest first, so "the first destination" (the Send default when a tag has
/// no rule) is the one the user added first.
#[tauri::command]
pub async fn api_list_destinations(state: State<'_, AppState>) -> Result<Vec<Destination>, String> {
    core_destinations::list_destinations(state.db_manager.pool()).await
}

/// A fresh signing secret for the New webhook form (shown once, then only
/// ever used to sign).
#[tauri::command]
pub fn api_generate_webhook_secret() -> String {
    core_destinations::generate_secret()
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
    core_destinations::create_destination(state.db_manager.pool(), &name, &url, &secret, send_transcript, send_consent)
        .await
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
    core_destinations::validate_destination_url(&url)?;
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
    core_destinations::test_destination(&url, &secret, send_transcript, send_consent, env!("CARGO_PKG_VERSION")).await
}
