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
    let pool = state.db_manager.pool();

    let reset = WebhookDeliveriesRepository::reset_for_manual_retry(pool, &delivery_id)
        .await
        .map_err(|e| format!("Failed to reset delivery for retry: {}", e))?;

    if !reset {
        return Ok(false);
    }

    let delivery = WebhookDeliveriesRepository::get(pool, &delivery_id)
        .await
        .map_err(|e| format!("Failed to load delivery: {}", e))?
        .ok_or_else(|| "Delivery not found".to_string())?;

    let webhook = WebhooksRepository::get(pool, &delivery.webhook_id)
        .await
        .map_err(|e| format!("Failed to load webhook: {}", e))?
        .ok_or_else(|| "Webhook for this delivery no longer exists".to_string())?;

    crate::webhooks::delivery_worker::spawn_attempt(pool.clone(), webhook, delivery);

    Ok(true)
}

/// Spawned once at startup (see `lib.rs`), guarded on `AppState` being managed
/// (it isn't yet on a first launch that hasn't completed onboarding).
pub fn spawn_startup_resume(pool: sqlx::SqlitePool) {
    tauri::async_runtime::spawn(async move {
        crate::webhooks::delivery_worker::resume_pending_deliveries(pool).await;
    });
}
