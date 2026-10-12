//! Microsoft Graph's `calendarView`. The mapping lives in `skjald_core::calendar::microsoft`, shared
//! with the native app; this keeps the call shape the commands use.

use chrono::{DateTime, Utc};
use skjald_core::calendar::Endpoints;

pub use skjald_core::calendar::microsoft::best_matching_event;
pub use skjald_core::calendar::{CalendarEvent, EventAttendee as CalendarEventAttendee};

/// Lists events on the connected account's default calendar overlapping `[time_min, time_max]`.
/// `account_email` derives `is_self` on each attendee (Graph has no boolean like Google's `self`).
pub async fn list_events_in_window(
    access_token: &str,
    account_email: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    skjald_core::calendar::microsoft::list_events_in_window(
        &Endpoints::default(),
        access_token,
        account_email,
        time_min,
        time_max,
    )
    .await
}
