//! Calendar-time-triggered meeting reminders: a second, complementary trigger to
//! `meeting_detector`'s window-polling. Fires the same native Record/Ignore notification
//! (`meeting_detector::notification::show_meeting_notification`) at a calendar event's start
//! time and configured lead times before it, for events carrying a joinable meeting link -
//! independent of whether any meeting-app window is ever open.
//!
//! Desktop-only: `show_meeting_notification` no-ops on iOS (no native action-button API to
//! call into there), and iOS has no persistent background execution to run this poller in
//! anyway - iOS instead schedules local notifications from the frontend on each foreground,
//! see `frontend/src/lib/calendarReminders.ts`.

mod poller;

pub use poller::start;
