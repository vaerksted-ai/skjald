//! "Outcome ready": what happens once a meeting's outcome has been written.
//!
//! 1. If the meeting's tag has a rule, the outcome goes to that destination
//!    (`outcome.created`, or `outcome.updated` when it already went there).
//!    Tagging a finished meeting never sends -- only this moment does.
//! 2. If the app is not in the foreground, one local notification per
//!    meeting, ever. Never a progress ping.
//!
//! Copy (README §6):
//!   title     "<session title> is ready"
//!   subtitle  "<tag> · written on this phone"
//!   body      "3 decisions, 4 actions. Nothing has been sent; it waits for you."
//!          or "3 decisions, 4 actions. Sent to Maskin as Roadmap asks."
//!   actions   Open outcome · Send…            (category `outcome-ready-send`)
//!          or Open outcome · Read transcript  (category `outcome-ready-sent`)

use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::notifications::commands::NotificationManagerState;
use crate::record_flow::events;
use crate::notifications::types::{Notification, NotificationPriority, NotificationTimeout, NotificationType};
use crate::webhooks::outcome::{self, DeviceInfo};
use log::{error, info, warn};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime};

/// Action-button categories. Registered from the frontend with the
/// notification plugin's `registerActionTypes` (as `calendarReminders.ts` does).
pub const ACTION_TYPE_SEND: &str = "outcome-ready-send";
pub const ACTION_TYPE_SENT: &str = "outcome-ready-sent";
pub const ACTION_OPEN: &str = "open-outcome";
pub const ACTION_SEND: &str = "send";
pub const ACTION_READ_TRANSCRIPT: &str = "read-transcript";

/// How long to wait for an automatic send's first attempt before deciding
/// the notification's wording. The webhook HTTP client times out at 12 s.
const AUTO_SEND_WAIT: Duration = Duration::from_secs(15);

/// Whether the app is in front. Desktop: main-window focus (lib.rs). iOS: the
/// frontend reports page visibility through `set_app_foreground`.
static APP_FOREGROUND: AtomicBool = AtomicBool::new(true);

pub fn set_foreground(foreground: bool) {
    APP_FOREGROUND.store(foreground, Ordering::SeqCst);
}

pub fn is_foreground() -> bool {
    APP_FOREGROUND.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn set_app_foreground(foreground: bool) {
    set_foreground(foreground);
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeReadyCopy {
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub action_type_id: &'static str,
}

/// `sent_to` is the destination name when the tag's rule delivered it.
pub fn compose_copy(
    session_title: &str,
    tag: Option<&str>,
    decisions: usize,
    actions: usize,
    sent_to: Option<&str>,
    device_noun: &str,
) -> OutcomeReadyCopy {
    let counts = format!(
        "{} {}, {} {}.",
        decisions,
        if decisions == 1 { "decision" } else { "decisions" },
        actions,
        if actions == 1 { "action" } else { "actions" },
    );
    let (body, action_type_id) = match (sent_to, tag) {
        (Some(destination), Some(tag)) => (
            format!("{} Sent to {} as {} asks.", counts, destination, tag),
            ACTION_TYPE_SENT,
        ),
        _ => (
            format!("{} Nothing has been sent; it waits for you.", counts),
            ACTION_TYPE_SEND,
        ),
    };
    let subtitle = match tag {
        Some(tag) => format!("{} · written on this {}", tag, device_noun),
        None => format!("Written on this {}", device_noun),
    };
    OutcomeReadyCopy {
        title: format!("{} is ready", session_title),
        subtitle,
        body,
        action_type_id,
    }
}

/// "phone" / "iPad" / "Mac" -- the README's copy says "this phone"; the same
/// sentence on the other devices names them instead.
pub fn device_noun() -> &'static str {
    #[cfg(target_os = "ios")]
    {
        if outcome::device_model().starts_with("iPad") {
            "iPad"
        } else {
            "phone"
        }
    }
    #[cfg(target_os = "macos")]
    {
        "Mac"
    }
    #[cfg(not(any(target_os = "ios", target_os = "macos")))]
    {
        "computer"
    }
}

/// `(ok, statusCode)` for `send-complete`, from the delivery's first attempt.
/// No attempt recorded in time (still retrying) reads as not ok, no status.
pub fn send_result(first_attempt: Option<&crate::database::models::WebhookDelivery>) -> (bool, Option<i64>) {
    match first_attempt {
        Some(d) => (d.status == "success", d.response_status_code),
        None => (false, None),
    }
}

/// Call once an outcome has been saved. Never blocks the caller for long:
/// spawn it.
pub async fn handle_outcome_written<R: Runtime>(app: AppHandle<R>, pool: SqlitePool, meeting_id: String) {
    let meeting = match MeetingsRepository::get_meeting_metadata(&pool, &meeting_id).await {
        Ok(Some(m)) => m,
        Ok(None) => return,
        Err(e) => {
            error!("outcome_ready: failed to load meeting {}: {}", meeting_id, e);
            return;
        }
    };
    let content = match outcome::load_outcome(&pool, &meeting_id).await {
        Ok(Some(c)) => c,
        Ok(None) => return,
        Err(e) => {
            error!("outcome_ready: {}", e);
            return;
        }
    };

    let device = DeviceInfo::current(app.package_info().version.to_string());
    // "Delete audio after the outcome" (Settings): the outcome now exists.
    let roots = crate::retention::recordings_roots(&app).await;
    crate::retention::after_outcome_written(&pool, &meeting_id, &roots).await;
    let mut sent_to: Option<String> = None;
    if let Some(tag) = meeting.tag.as_deref() {
        match WebhooksRepository::find_by_auto_tag(&pool, tag).await {
            Ok(Some(destination)) => {
                let name = destination.name.clone().unwrap_or_else(|| destination.url.clone());
                let destination_id = destination.id.clone();
                match outcome::send_outcome(&pool, &meeting_id, destination, &device).await {
                    Ok(delivery) => {
                        info!("outcome_ready: {} sent automatically for tag {}", meeting_id, tag);
                        let first = outcome::wait_for_first_attempt(&pool, &delivery.id, AUTO_SEND_WAIT).await;
                        let (ok, status_code) = send_result(first.as_ref());
                        events::emit_send_complete(&app, &meeting_id, &destination_id, ok, status_code);
                        if ok {
                            sent_to = Some(name);
                        }
                    }
                    Err(e) => {
                        warn!("outcome_ready: automatic send for {} failed to start: {}", meeting_id, e);
                        events::emit_send_complete(&app, &meeting_id, &destination_id, false, None);
                    }
                }
            }
            Ok(None) => {}
            Err(e) => error!("outcome_ready: failed to look up the rule for tag {}: {}", tag, e),
        }
    }

    if is_foreground() {
        return;
    }
    match MeetingsRepository::try_claim_outcome_notification(&pool, &meeting_id).await {
        Ok(true) => {}
        Ok(false) => return,
        Err(e) => {
            error!("outcome_ready: failed to claim notification for {}: {}", meeting_id, e);
            return;
        }
    }

    let copy = compose_copy(
        &meeting.title,
        meeting.tag.as_deref(),
        content.decisions.len(),
        content.actions.len(),
        sent_to.as_deref(),
        device_noun(),
    );
    let mut notification = Notification::new(copy.title, copy.body, NotificationType::OutcomeReady)
        .with_priority(NotificationPriority::Normal)
        .with_timeout(NotificationTimeout::Default);
    notification.subtitle = Some(copy.subtitle);
    notification.action_type_id = Some(copy.action_type_id.to_string());
    notification.extra.insert("meetingId".into(), meeting_id.clone());
    notification.extra.insert("kind".into(), "outcome_ready".into());

    let Some(state) = app.try_state::<NotificationManagerState<R>>() else {
        warn!("outcome_ready: notification manager not available");
        return;
    };
    let guard = state.read().await;
    match guard.as_ref() {
        Some(manager) => {
            if let Err(e) = manager.show_notification(notification).await {
                error!("outcome_ready: failed to show notification: {}", e);
            }
        }
        None => warn!("outcome_ready: notification manager not initialised yet"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_when_nothing_was_sent() {
        let c = compose_copy("Roadmap review — Q3 scope", Some("Roadmap"), 3, 4, None, "phone");
        assert_eq!(c.title, "Roadmap review — Q3 scope is ready");
        assert_eq!(c.subtitle, "Roadmap · written on this phone");
        assert_eq!(c.body, "3 decisions, 4 actions. Nothing has been sent; it waits for you.");
        assert_eq!(c.action_type_id, ACTION_TYPE_SEND);
    }

    #[test]
    fn copy_when_the_rule_sent_it() {
        let c = compose_copy("Roadmap review — Q3 scope", Some("Roadmap"), 3, 4, Some("Maskin"), "phone");
        assert_eq!(c.body, "3 decisions, 4 actions. Sent to Maskin as Roadmap asks.");
        assert_eq!(c.action_type_id, ACTION_TYPE_SENT);
    }

    #[test]
    fn send_result_reads_the_first_attempt() {
        use crate::database::models::WebhookDelivery;
        let now = chrono::Utc::now();
        let delivery = |status: &str, code: Option<i64>| WebhookDelivery {
            id: "d".into(),
            webhook_id: "w".into(),
            event_type: "outcome.created".into(),
            payload: "{}".into(),
            payload_mode: "full_content".into(),
            status: status.into(),
            attempt_count: 1,
            max_attempts: 5,
            next_retry_at: None,
            last_error: None,
            response_status_code: code,
            response_body_snippet: None,
            created_at: now,
            updated_at: now,
            delivered_at: None,
            meeting_id: Some("m".into()),
            payload_hash: None,
        };
        assert_eq!(send_result(Some(&delivery("success", Some(204)))), (true, Some(204)));
        assert_eq!(send_result(Some(&delivery("retrying", Some(503)))), (false, Some(503)));
        assert_eq!(send_result(Some(&delivery("retrying", None))), (false, None));
        assert_eq!(send_result(None), (false, None));
    }

    #[test]
    fn copy_singular_counts_and_untagged() {
        let c = compose_copy("Standup", None, 1, 1, None, "Mac");
        assert_eq!(c.subtitle, "Written on this Mac");
        assert_eq!(c.body, "1 decision, 1 action. Nothing has been sent; it waits for you.");
    }
}
