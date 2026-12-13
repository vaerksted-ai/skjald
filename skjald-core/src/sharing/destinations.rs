//! What the Send surface needs: the destinations (named webhooks) with their latest result, one
//! tap to send an outcome and wait for its first attempt, a session's send history, "Retry
//! now", and the text Copy puts on the clipboard.

use super::delivery_worker;
use super::outcome::{self, DeviceInfo};
use crate::database::models::WebhookDelivery;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::database::repositories::webhook_delivery::WebhookDeliveriesRepository;
use sqlx::SqlitePool;

// The destination list (types and loader) is the Settings side's; Send re-exports it so there is one
// definition for both. `crate::settings::destinations`.
pub use crate::settings::destinations::{list_destinations, to_destination, Destination, DestinationResult};

/// How long a send waits for the destination's first answer before reporting it as pending.
pub const FIRST_ATTEMPT_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// Sends a meeting's outcome to one destination now ("Send to <destination>").
/// Returns the delivery after its first attempt (or once the wait runs out),
/// so the Send sheet can show done / failed with the status code and attempt.
pub async fn send_outcome_now(
    pool: &SqlitePool,
    meeting_id: &str,
    webhook_id: &str,
    device: &DeviceInfo,
) -> Result<WebhookDelivery, String> {
    let webhook = WebhooksRepository::get(pool, webhook_id)
        .await
        .map_err(|e| format!("Failed to load destination: {}", e))?
        .ok_or_else(|| "Destination not found".to_string())?;
    let delivery = outcome::send_outcome(pool, meeting_id, webhook, device).await?;
    Ok(outcome::wait_for_first_attempt(pool, &delivery.id, FIRST_ATTEMPT_WAIT)
        .await
        .unwrap_or(delivery))
}

/// Every outcome delivery for a meeting, newest first -- the session's `sent` list.
pub async fn list_meeting_sends(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<WebhookDelivery>, String> {
    WebhookDeliveriesRepository::list_for_meeting(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load sends: {}", e))
}

/// "Retry now": false when the delivery already succeeded.
pub async fn retry_delivery(pool: &SqlitePool, delivery_id: &str) -> Result<bool, String> {
    delivery_worker::retry_now(pool, delivery_id).await
}

/// "Monday 27 September · 52 min"; the length is left out when it is not known. The
/// session screen's date line (`outcomeWhen` in the web UI), in the device's time zone.
pub fn outcome_when(started_at: &str, duration: Option<f64>) -> String {
    let day = chrono::DateTime::parse_from_rfc3339(started_at)
        .map(|d| d.with_timezone(&chrono::Local).format("%A %-d %B").to_string())
        .unwrap_or_else(|_| started_at.to_string());
    match duration.filter(|d| *d > 0.0) {
        Some(d) => format!("{} · {} min", day, ((d / 60.0).round() as i64).max(1)),
        None => day,
    }
}

/// The outcome as plain text, for Copy: title, date line, lede, Decided, To do. A ticked action
/// (`sessions::ticks`, stored in the core) is "- [x]".
pub async fn outcome_copy_text(pool: &SqlitePool, meeting_id: &str) -> Result<String, String> {
    let session = crate::timeline::load_timeline_for(pool, Some(meeting_id))
        .await
        .map_err(|e| format!("Failed to load the session: {}", e))?
        .into_iter()
        .next()
        .ok_or_else(|| "Session not found".to_string())?;
    let content = outcome::load_outcome(pool, meeting_id).await?.unwrap_or_default();
    let done = crate::sessions::ticks::load_ticks(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load the to-do ticks: {}", e))?;

    let mut parts: Vec<String> = vec![session.title.clone(), outcome_when(&session.started_at, session.duration)];
    // Professional use: the person or case and the Draft or Reviewed mark (nothing while it is off).
    parts.extend(crate::professional::export_lines(pool, meeting_id).await);
    if !content.summary.trim().is_empty() {
        parts.push(String::new());
        parts.push(content.summary.trim().to_string());
    }
    if !content.decisions.is_empty() {
        parts.push(String::new());
        parts.push("Decided".to_string());
        for d in &content.decisions {
            parts.push(format!("- {}", outcome::split_timestamp(d).1));
        }
    }
    if !content.actions.is_empty() {
        parts.push(String::new());
        parts.push("To do".to_string());
        for a in &content.actions {
            let (text, owner) = outcome::split_owner(&outcome::split_timestamp(a).1);
            let tick = if done.contains(&crate::sessions::ticks::item_key(&text)) { 'x' } else { ' ' };
            let owner = owner.map(|o| format!(" · {}", o)).unwrap_or_default();
            parts.push(format!("- [{}] {}{}", tick, text, owner));
        }
    }
    Ok(parts.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sharing::test_receiver::TestReceiver;
    use crate::test_support::test_pool;
    use chrono::Utc;

    const MD: &str = "**Summary**\n\nScope for Q3 was cut to two things.\n\n**Key Decisions**\n\n- [21:14] Launch date moves to 12 September.\n\n**Action Items**\n\n1. Re-cut the QA plan — Owner: Mette\n2. Ask Bergman for the price band";

    async fn seed(pool: &SqlitePool) {
        let now = Utc::now();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, started_at, ended_at) VALUES ('m1', 'Roadmap review', ?, ?, '2026-07-28T14:02:00+00:00', '2026-07-28T14:50:00+00:00')",
        )
        .bind(now)
        .bind(now)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO summary_processes (meeting_id, status, created_at, updated_at, result) VALUES ('m1', 'completed', ?, ?, ?)")
            .bind(now)
            .bind(now)
            .bind(serde_json::json!({ "markdown": MD }).to_string())
            .execute(pool)
            .await
            .unwrap();
    }

    #[test]
    fn the_date_line_names_the_day_and_rounds_the_length() {
        let line = outcome_when("2026-07-28T12:00:00+00:00", Some(2880.0));
        assert!(line.ends_with(" · 48 min"), "{line}");
        assert!(line.contains("July"), "{line}");
        assert!(!outcome_when("2026-07-28T12:00:00+00:00", None).contains('·'));
        assert!(outcome_when("2026-07-28T12:00:00+00:00", Some(10.0)).ends_with("1 min"));
    }

    #[tokio::test]
    async fn copy_text_has_the_outcome_sections_and_ticks() {
        let pool = test_pool().await;
        seed(&pool).await;
        crate::sessions::ticks::set_tick(&pool, "m1", &crate::sessions::ticks::item_key("Ask Bergman for the price band"), true)
            .await
            .unwrap();
        let text = outcome_copy_text(&pool, "m1").await.unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "Roadmap review");
        assert!(lines[1].ends_with("48 min"), "{}", lines[1]);
        assert!(text.contains("\n\nScope for Q3 was cut to two things.\n\nDecided\n- Launch date moves to 12 September.\n\nTo do\n"), "{text}");
        assert!(text.contains("- [ ] Re-cut the QA plan · Mette"), "{text}");
        assert!(text.ends_with("- [x] Ask Bergman for the price band"), "{text}");
        assert!(outcome_copy_text(&pool, "nope").await.is_err());
    }

    #[tokio::test]
    async fn destinations_list_oldest_first_with_their_last_result() {
        let pool = test_pool().await;
        seed(&pool).await;
        let receiver = TestReceiver::start().await;
        let first = WebhooksRepository::create_destination(&pool, "Maskin", &receiver.url, None, false, true).await.unwrap();
        WebhooksRepository::create_destination(&pool, "Notion", "https://x.test/n", None, true, false).await.unwrap();

        let before = list_destinations(&pool).await.unwrap();
        assert_eq!(before.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["Maskin", "Notion"]);
        assert!(before[0].last_result.is_none());

        let device = DeviceInfo { model: "test".into(), app_version: "0".into() };
        let delivery = send_outcome_now(&pool, "m1", &first.id, &device).await.unwrap();
        assert_eq!(delivery.status, "success");
        assert_eq!(delivery.response_status_code, Some(200));

        let after = list_destinations(&pool).await.unwrap();
        assert!(after[0].last_result.as_ref().is_some_and(|r| r.ok));
        assert!(after[1].last_result.is_none());

        let sends = list_meeting_sends(&pool, "m1").await.unwrap();
        assert_eq!(sends.len(), 1);
        assert!(!retry_delivery(&pool, &delivery.id).await.unwrap(), "a delivered send is not retried");
    }

    #[tokio::test]
    async fn a_failing_destination_reports_the_attempt_and_retries_on_demand() {
        let pool = test_pool().await;
        seed(&pool).await;
        let receiver = TestReceiver::start().await;
        receiver.set_status(400);
        let hook = WebhooksRepository::create_destination(&pool, "Maskin", &receiver.url, None, false, true).await.unwrap();
        let device = DeviceInfo { model: "test".into(), app_version: "0".into() };

        let delivery = send_outcome_now(&pool, "m1", &hook.id, &device).await.unwrap();
        assert_eq!(delivery.status, "failed");
        assert_eq!(delivery.response_status_code, Some(400));
        assert_eq!(delivery.attempt_count, 1);

        receiver.set_status(200);
        assert!(retry_delivery(&pool, &delivery.id).await.unwrap());
        receiver.wait_for(2, std::time::Duration::from_secs(3)).await;
        let sends = loop {
            let sends = list_meeting_sends(&pool, "m1").await.unwrap();
            if sends[0].status == "success" {
                break sends;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        };
        assert_eq!(sends[0].attempt_count, 2);
    }

    #[tokio::test]
    async fn an_unknown_destination_or_a_missing_outcome_is_an_error() {
        let pool = test_pool().await;
        let device = DeviceInfo { model: "test".into(), app_version: "0".into() };
        assert_eq!(send_outcome_now(&pool, "m1", "nope", &device).await.unwrap_err(), "Destination not found");
    }
}
