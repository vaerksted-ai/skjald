//! Google Calendar's events list. The mapping lives in `skjald_core::calendar::google`, shared with
//! the native app; this keeps the call shape the commands use.

use chrono::{DateTime, Utc};
use skjald_core::calendar::Endpoints;

pub use skjald_core::calendar::google::best_matching_event;
pub use skjald_core::calendar::{CalendarEvent, EventAttendee as CalendarEventAttendee};

/// Fetches events on the connected user's primary calendar overlapping `[time_min, time_max]`.
pub async fn list_events_in_window(
    access_token: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    skjald_core::calendar::google::list_events_in_window(&Endpoints::default(), access_token, time_min, time_max).await
}
