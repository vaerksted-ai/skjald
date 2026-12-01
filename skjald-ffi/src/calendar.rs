//! Google and Outlook calendars: sign-in, connection, disconnect and upcoming events. Owned by the
//! "calendars" feature. Apple Calendar is read in Swift (EventKit) and is not here.
//!
//! The sign-in is two calls around Swift's `ASWebAuthenticationSession`:
//! `calendar_begin_sign_in` -> show `auth_url` with `callback_scheme` -> `calendar_complete_sign_in`
//! with the redirect URL it returns.

use crate::{SkjaldCore, SkjaldError};
use skjald_core::calendar::{self, ClientIds, Endpoints, Provider};
use skjald_core::host::Host;
use std::sync::Mutex;

/// The build's OAuth client ids (see `skjald_core::calendar::ClientIds`). Swift sets them once at
/// launch from the Info.plist keys the build phase writes.
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct CalendarClientIds {
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub microsoft_client_id: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CalendarSignIn {
    pub flow_id: String,
    pub auth_url: String,
    pub callback_scheme: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct CalendarConnection {
    /// "google" | "microsoft".
    pub provider: String,
    pub email: String,
    /// RFC3339.
    pub connected_at: String,
}

/// An upcoming event from a connected Google or Outlook calendar.
#[derive(Debug, Clone, uniffi::Record)]
pub struct CalendarUpcomingEvent {
    pub id: String,
    /// "google" | "microsoft".
    pub source: String,
    pub summary: String,
    /// RFC3339.
    pub start: String,
    pub end: String,
    pub calendar_link: Option<String>,
    pub meeting_link: Option<String>,
    pub location: Option<String>,
    pub attendees: Vec<String>,
    pub sources: Vec<String>,
    pub also_ids: Vec<String>,
}

impl From<calendar::UpcomingEvent> for CalendarUpcomingEvent {
    fn from(e: calendar::UpcomingEvent) -> Self {
        CalendarUpcomingEvent {
            id: e.id,
            source: e.source,
            summary: e.summary,
            start: e.start.to_rfc3339(),
            end: e.end.to_rfc3339(),
            calendar_link: e.calendar_link,
            meeting_link: e.meeting_link,
            location: e.location,
            attendees: e.attendees,
            sources: e.sources,
            also_ids: e.also_ids,
        }
    }
}

static CLIENT_IDS: Mutex<Option<ClientIds>> = Mutex::new(None);

fn client_ids() -> ClientIds {
    CLIENT_IDS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// The Google client id Swift set at launch, for the account sign-in (which shares the calendar's client).
pub(crate) fn google_client_id() -> Option<String> {
    client_ids().google_client_id
}

fn provider(name: &str) -> Result<Provider, SkjaldError> {
    Provider::parse(name).ok_or_else(|| SkjaldError::Failed { message: format!("Unknown calendar provider '{name}'") })
}

fn failed(message: String) -> SkjaldError {
    SkjaldError::Failed { message }
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Sets the build's OAuth client ids. Call once at launch; absent ones leave that provider
    /// "not available in this version".
    pub fn calendar_set_client_ids(&self, ids: CalendarClientIds) {
        let ids = ClientIds {
            google_client_id: ids.google_client_id.filter(|s| !s.is_empty()),
            google_client_secret: ids.google_client_secret.filter(|s| !s.is_empty()),
            microsoft_client_id: ids.microsoft_client_id.filter(|s| !s.is_empty()),
        };
        *CLIENT_IDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(ids);
    }

    /// Whether this build has a client id for `provider` ("google" | "microsoft").
    pub fn calendar_is_configured(&self, provider_name: String) -> bool {
        provider(&provider_name).map(|p| client_ids().is_configured(p)).unwrap_or(false)
    }

    /// Starts a sign-in. Show `auth_url` in an `ASWebAuthenticationSession` with `callback_scheme`.
    pub fn calendar_begin_sign_in(&self, provider_name: String) -> Result<CalendarSignIn, SkjaldError> {
        let request = calendar::service::begin_sign_in(provider(&provider_name)?, &client_ids(), &Endpoints::default())
            .map_err(failed)?;
        Ok(CalendarSignIn {
            flow_id: request.flow_id,
            auth_url: request.auth_url,
            callback_scheme: request.callback_scheme,
        })
    }

    /// Forgets a sign-in the person closed.
    pub fn calendar_cancel_sign_in(&self, flow_id: String) {
        calendar::service::cancel_sign_in(&flow_id);
    }

    /// Finishes a sign-in with the redirect URL the browser sheet returned. Returns the account's
    /// email, and emits `calendar-changed` so Home and Settings reload.
    pub async fn calendar_complete_sign_in(
        &self,
        flow_id: String,
        callback_url: String,
    ) -> Result<String, SkjaldError> {
        let email = calendar::service::complete_sign_in(
            &self.pool,
            &Endpoints::default(),
            &client_ids(),
            &flow_id,
            &callback_url,
        )
        .await
        .map_err(failed)?;
        self.host.emit("calendar-changed", serde_json::json!({ "email": email }));
        Ok(email)
    }

    /// The connected account for `provider`, or none.
    pub async fn calendar_connection(&self, provider_name: String) -> Result<Option<CalendarConnection>, SkjaldError> {
        let p = provider(&provider_name)?;
        let status = calendar::service::status(&self.pool, p).await.map_err(failed)?;
        Ok(status.map(|s| CalendarConnection {
            provider: p.as_str().to_string(),
            email: s.email,
            connected_at: s.connected_at.to_rfc3339(),
        }))
    }

    /// Removes the stored connection (Google's token is revoked first, best effort).
    pub async fn calendar_disconnect(&self, provider_name: String) -> Result<(), SkjaldError> {
        calendar::service::disconnect(&self.pool, &Endpoints::default(), provider(&provider_name)?)
            .await
            .map_err(failed)?;
        self.host.emit("calendar-changed", serde_json::json!({}));
        Ok(())
    }

    /// Upcoming events from the connected Google and Outlook calendars (next 14 days), each
    /// meeting once, soonest first. A provider that fails or is not connected adds nothing.
    pub async fn calendar_upcoming_events(&self, limit: u32) -> Vec<CalendarUpcomingEvent> {
        calendar::service::upcoming_events_now(&self.pool, &Endpoints::default(), &client_ids(), limit as usize)
            .await
            .events
            .into_iter()
            .map(Into::into)
            .collect()
    }
}
