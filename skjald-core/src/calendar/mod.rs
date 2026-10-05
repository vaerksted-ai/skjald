//! Google and Outlook calendars: the sign-in (OAuth, Authorization Code + PKCE), token storage and
//! refresh, event fetching and mapping, and the duplicate rule. No Tauri here.
//!
//! The Tauri app wraps these functions (`frontend/src-tauri/src/calendar`); the SwiftUI app reaches
//! them through `skjald-ffi/src/calendar.rs`. What differs per host is only how the browser sign-in
//! is shown (a loopback listener on desktop, `ASWebAuthenticationSession` on iPhone) and where the
//! OAuth client ids come from; both are passed in, never read from the environment here.
//!
//! Apple Calendar (EventKit) is read natively and is not in this module. `merge::merge_duplicate_events`
//! is the rule that joins the three sources; the Swift twin is `Features/Home/EventMerger.swift`.

pub mod endpoints;
pub mod google;
pub mod merge;
pub mod microsoft;
pub mod oauth;
pub mod service;
pub mod store;
pub mod types;

#[cfg(test)]
mod tests;

pub use endpoints::Endpoints;
pub use service::{ClientIds, SignInRequest};
pub use types::{CalendarEvent, ConnectionStatus, EventAttendee, Provider, UpcomingEvent};
