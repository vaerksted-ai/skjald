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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
    use crate::test_support::{test_pool, TestReceiver};
    use std::time::Duration;

    async fn create_webhook(pool: &SqlitePool, url: &str, event_types: &[&str]) -> crate::database::models::Webhook {
        let event_types: Vec<String> = event_types.iter().map(|s| s.to_string()).collect();
        WebhooksRepository::create(pool, url, None, &event_types, "metadata_only")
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
}
