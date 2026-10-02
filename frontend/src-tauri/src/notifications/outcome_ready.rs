//! "Outcome ready": what happens once a meeting's outcome has been written.
//!
//! 1. If the meeting's tag has a rule, the outcome goes to that destination
//!    (`outcome.created`, or `outcome.updated` when it already went there).
//!    Tagging a finished meeting never sends -- only this moment does.
//! 2. If the app is not in the foreground, one local notification per
//!    meeting, ever. Never a progress ping.
//!
//! Copy (design v5.1, prototype `notifs`):
//!   title     "<session title> is written up"
//!   body      "Three decisions, two to-dos, one name I was unsure about."
//!             (spelled-out counts, only the parts that exist; " Sent to Maskin." when a
//!             tag rule already delivered it)
//!   actions   Open · Send to <Destination>   (category `outcome-ready-send:<webhook id>`)
//!          or Open                           (category `outcome-ready-open`; nothing to send
//!                                             to, or the rule already sent it)
//!
//! Desktop's notification plugin has no action buttons, so on desktop only the title and
//! body show; the action categories are an iOS feature.

use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::webhook::WebhooksRepository;
use crate::notifications::commands::NotificationManagerState;
use crate::record_flow::events;
use crate::notifications::types::{Notification, NotificationPriority, NotificationTimeout, NotificationType};
use crate::webhooks::outcome::{self, DeviceInfo};
use log::{error, info, warn};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime};

/// Action-button categories. Registered from the frontend with the
/// notification plugin's `registerActionTypes` (as `calendarReminders.ts` does).
pub const ACTION_TYPE_OPEN: &str = "outcome-ready-open";
/// Prefix of the per-destination category: `outcome-ready-send:<webhook id>`. The frontend
/// registers one per enabled destination because a category's button titles are fixed
/// ("Send to Notion").
pub const ACTION_TYPE_SEND_PREFIX: &str = "outcome-ready-send:";
pub const ACTION_OPEN: &str = "open-outcome";
pub const ACTION_SEND: &str = "send";

/// How long to wait for an automatic send's first attempt before deciding
/// the notification's wording. The webhook HTTP client times out at 12 s.
const AUTO_SEND_WAIT: Duration = Duration::from_secs(15);

/// Whether the app is in front. Desktop: main-window focus (lib.rs). iOS: the
/// frontend reports page visibility through `set_app_foreground`.
static APP_FOREGROUND: AtomicBool = AtomicBool::new(true);

/// Counts the times the app came to the front, so a waiter can tell "in front again" from
/// "the flag was never lowered".
static FOREGROUND_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn set_foreground(foreground: bool) {
    if foreground && !APP_FOREGROUND.swap(true, Ordering::SeqCst) {
        FOREGROUND_EPOCH.fetch_add(1, Ordering::SeqCst);
    } else if !foreground {
        APP_FOREGROUND.store(false, Ordering::SeqCst);
    }
}

pub fn foreground_epoch() -> u64 {
    FOREGROUND_EPOCH.load(Ordering::SeqCst)
}

pub fn is_foreground() -> bool {
    APP_FOREGROUND.load(Ordering::SeqCst)
}

#[tauri::command]
pub fn set_app_foreground<R: tauri::Runtime>(app: tauri::AppHandle<R>, foreground: bool) {
    set_foreground(foreground);
    if foreground {
        // Back in front: settle the Skjald Cloud jobs that finished while the app was away.
        tauri::async_runtime::spawn(async move {
            crate::record_flow::cloud_process::resume_pending(&app).await;
        });
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeReadyCopy {
    pub title: String,
    pub body: String,
    pub action_type_id: String,
}

/// 0-12 in words, the rest as digits ("Three decisions", "14 to-dos").
pub fn spell_count(n: usize) -> String {
    const WORDS: [&str; 13] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    ];
    WORDS.get(n).map(|w| w.to_string()).unwrap_or_else(|| n.to_string())
}

/// "Three decisions, two to-dos, one name I was unsure about." Only the parts that exist;
/// empty when there is nothing to count.
pub fn counts_line(decisions: usize, actions: usize, unsure_names: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    let plural = |n: usize, one: &str, many: &str| format!("{} {}", spell_count(n), if n == 1 { one } else { many });
    if decisions > 0 {
        parts.push(plural(decisions, "decision", "decisions"));
    }
    if actions > 0 {
        parts.push(plural(actions, "to-do", "to-dos"));
    }
    if unsure_names > 0 {
        parts.push(format!(
            "{} {} I was unsure about",
            spell_count(unsure_names),
            if unsure_names == 1 { "name" } else { "names" }
        ));
    }
    if parts.is_empty() {
        return String::new();
    }
    let line = parts.join(", ");
    let mut chars = line.chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    format!("{}{}.", first, chars.as_str())
}

/// `sent_to` is the destination name when the tag's rule delivered it; `send_action` is the
/// `(webhook id, name)` the Send button would go to, when one is configured and nothing was
/// sent yet.
pub fn compose_copy(
    session_title: &str,
    decisions: usize,
    actions: usize,
    unsure_names: usize,
    sent_to: Option<&str>,
    send_action: Option<(&str, &str)>,
) -> OutcomeReadyCopy {
    let mut body = counts_line(decisions, actions, unsure_names);
    if let Some(destination) = sent_to {
        if !body.is_empty() {
            body.push(' ');
        }
        body.push_str(&format!("Sent to {}.", destination));
    }
    if body.is_empty() {
        body = "Open it to read it.".to_string();
    }
    let action_type_id = match (sent_to, send_action) {
        (None, Some((id, _))) => format!("{}{}", ACTION_TYPE_SEND_PREFIX, id),
        _ => ACTION_TYPE_OPEN.to_string(),
    };
    OutcomeReadyCopy {
        title: format!("{} is written up", session_title),
        body,
        action_type_id,
    }
}

/// Distinct words the transcription engine was unsure of in this meeting (names and other
/// words it flagged). Corrections the user made afterwards are not subtracted.
async fn count_unsure_names(pool: &SqlitePool, meeting_id: &str) -> usize {
    match crate::database::repositories::transcript_confidence::for_meeting(pool, meeting_id).await {
        Ok(map) => map
            .values()
            .filter_map(|c| c.uncertain_word.as_deref())
            .map(|w| w.trim().to_lowercase())
            .filter(|w| !w.is_empty())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        Err(_) => 0,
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

    let unsure_names = count_unsure_names(&pool, &meeting_id).await;
    let send_action = match WebhooksRepository::list(&pool).await {
        Ok(list) => list.into_iter().find(|w| w.enabled).map(|w| {
            let name = w.name.clone().unwrap_or_else(|| w.url.clone());
            (w.id, name)
        }),
        Err(e) => {
            warn!("outcome_ready: failed to list destinations: {}", e);
            None
        }
    };
    let copy = compose_copy(
        &meeting.title,
        content.decisions.len(),
        content.actions.len(),
        unsure_names,
        sent_to.as_deref(),
        send_action.as_ref().map(|(id, name)| (id.as_str(), name.as_str())),
    );
    let mut notification = Notification::new(copy.title, copy.body, NotificationType::OutcomeReady)
        .with_priority(NotificationPriority::Normal)
        .with_timeout(NotificationTimeout::Default);
    notification.action_type_id = Some(copy.action_type_id);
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
    fn copy_matches_the_prototype() {
        let c = compose_copy("Kunde: pris og leveringstid", 3, 2, 1, None, Some(("w1", "Notion")));
        assert_eq!(c.title, "Kunde: pris og leveringstid is written up");
        assert_eq!(c.body, "Three decisions, two to-dos, one name I was unsure about.");
        assert_eq!(c.action_type_id, "outcome-ready-send:w1");
    }

    #[test]
    fn only_the_parts_that_exist() {
        assert_eq!(counts_line(0, 2, 0), "Two to-dos.");
        assert_eq!(counts_line(1, 0, 2), "One decision, two names I was unsure about.");
        assert_eq!(counts_line(14, 1, 0), "14 decisions, one to-do.");
        assert_eq!(counts_line(0, 0, 0), "");
    }

    #[test]
    fn a_sent_outcome_offers_only_open() {
        let c = compose_copy("Standup", 1, 0, 0, Some("Maskin"), Some(("w1", "Maskin")));
        assert_eq!(c.body, "One decision. Sent to Maskin.");
        assert_eq!(c.action_type_id, ACTION_TYPE_OPEN);
        let none = compose_copy("Standup", 0, 0, 0, None, None);
        assert_eq!(none.body, "Open it to read it.");
        assert_eq!(none.action_type_id, ACTION_TYPE_OPEN);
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
}
