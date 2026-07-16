use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use crate::webhooks::delivery_worker;
use crate::webhooks::events::WebhookEvent;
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
