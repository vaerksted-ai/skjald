//! Microsoft Outlook / 365 Calendar through Graph. Ported from the Tauri crate's
//! `calendar/microsoft_oauth.rs` and `calendar/microsoft_client.rs`.

use super::endpoints::Endpoints;
use super::oauth::{TokenResponse, HTTP_TIMEOUT_SECS};
use super::types::{CalendarEvent, EventAttendee};
use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Deserialize;
use std::time::Duration;

/// `offline_access` is what yields a refresh token; `User.Read` lets `/me` return the account's
/// email; `Calendars.Read` is the only calendar permission (read-only).
pub const CALENDAR_SCOPES: &str = "openid profile email offline_access User.Read Calendars.Read";

/// The custom scheme the native app's redirect uses (`skjald://oauth/microsoft`). Must be a redirect
/// URI on the Azure app registration and match `CFBundleURLTypes`.
pub const IOS_CALLBACK_SCHEME: &str = "skjald";
pub const IOS_REDIRECT_URI: &str = "skjald://oauth/microsoft";

pub fn build_authorization_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
) -> Result<String, String> {
    let mut url = url::Url::parse(&endpoints.microsoft_auth)
        .map_err(|e| format!("Failed to build Microsoft authorization URL: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("response_mode", "query")
        .append_pair("scope", CALENDAR_SCOPES)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", csrf_state);
    Ok(url.to_string())
}

async fn post_token(endpoints: &Endpoints, form: &[(&str, &str)], what: &str) -> Result<TokenResponse, String> {
    let response = reqwest::Client::new()
        .post(&endpoints.microsoft_token)
        .form(form)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Microsoft's token endpoint: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("Microsoft token {what} failed ({status}): {body}"));
    }
    response
        .json::<TokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse Microsoft token response: {e}"))
}

/// No `client_secret`: Entra's "Mobile and desktop applications" platform is a public client, and
/// the token endpoint rejects a secret sent for one.
pub async fn exchange_code_for_tokens(
    endpoints: &Endpoints,
    client_id: &str,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, String> {
    post_token(
        endpoints,
        &[
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", code_verifier),
            ("redirect_uri", redirect_uri),
            ("grant_type", "authorization_code"),
            ("scope", CALENDAR_SCOPES),
        ],
        "exchange",
    )
    .await
}

pub async fn refresh_access_token(
    endpoints: &Endpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    post_token(
        endpoints,
        &[
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
            ("scope", CALENDAR_SCOPES),
        ],
        "refresh",
    )
    .await
}

// No `revoke_token`: Microsoft's v2.0 endpoint has no per-refresh-token revoke call for public
// clients. Disconnect only deletes the stored connection.

#[derive(Debug, Deserialize)]
struct UserInfo {
    #[serde(default)]
    mail: Option<String>,
    #[serde(default, rename = "userPrincipalName")]
    user_principal_name: Option<String>,
}

/// The account's own email from `/me`; `userPrincipalName` when `mail` is null (many personal accounts).
pub async fn fetch_account_email(endpoints: &Endpoints, access_token: &str) -> Result<String, String> {
    let response = reqwest::Client::new()
        .get(&endpoints.microsoft_me)
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to fetch Microsoft account info: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Microsoft Graph /me request returned status {}", response.status()));
    }
    let info: UserInfo =
        response.json().await.map_err(|e| format!("Failed to parse Microsoft Graph /me response: {e}"))?;
    info.mail
        .filter(|m| !m.is_empty())
        .or(info.user_principal_name)
        .ok_or_else(|| "Microsoft account has neither a mail nor userPrincipalName".to_string())
}

// MARK: Events

#[derive(Deserialize)]
struct EventsListResponse {
    #[serde(default)]
    value: Vec<RawEvent>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    id: String,
    #[serde(default)]
    subject: String,
    start: RawEventTime,
    end: RawEventTime,
    #[serde(default)]
    attendees: Vec<RawAttendee>,
    #[serde(rename = "webLink")]
    web_link: Option<String>,
    #[serde(rename = "onlineMeeting")]
    online_meeting: Option<RawOnlineMeeting>,
    #[serde(default, rename = "isAllDay")]
    is_all_day: bool,
    #[serde(default, rename = "isCancelled")]
    is_cancelled: bool,
    #[serde(default)]
    location: Option<RawLocation>,
}

#[derive(Deserialize)]
struct RawLocation {
    #[serde(default, rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Deserialize)]
struct RawOnlineMeeting {
    #[serde(rename = "joinUrl")]
    join_url: Option<String>,
}

#[derive(Deserialize)]
struct RawEventTime {
    // With `Prefer: outlook.timezone="UTC"` Graph returns a naive datetime with no offset
    // ("2023-03-22T02:30:00.0000000"), unlike Google's RFC3339.
    #[serde(rename = "dateTime")]
    date_time: String,
}

#[derive(Deserialize)]
struct RawAttendee {
    #[serde(rename = "emailAddress")]
    email_address: RawEmailAddress,
}

#[derive(Deserialize)]
struct RawEmailAddress {
    #[serde(default)]
    name: Option<String>,
    address: String,
}

pub fn parse_graph_datetime(value: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|naive| naive.and_utc())
}

/// Maps a `calendarView` response body. `account_email` decides `is_self` per attendee (Graph has
/// no boolean for it). All-day events are left out.
pub fn parse_events(body: &str, account_email: &str) -> Result<Vec<CalendarEvent>, String> {
    let parsed: EventsListResponse =
        serde_json::from_str(body).map_err(|e| format!("Failed to parse Microsoft Calendar response: {e}"))?;
    let me = account_email.to_lowercase();
    Ok(parsed
        .value
        .into_iter()
        .filter(|raw| !raw.is_all_day && !raw.is_cancelled)
        .filter_map(|raw| {
            let start = parse_graph_datetime(&raw.start.date_time)?;
            let end = parse_graph_datetime(&raw.end.date_time)?;
            Some(CalendarEvent {
                id: raw.id,
                summary: raw.subject,
                start,
                end,
                attendees: raw
                    .attendees
                    .into_iter()
                    .map(|a| EventAttendee {
                        is_self: a.email_address.address.to_lowercase() == me,
                        email: a.email_address.address,
                        display_name: a.email_address.name,
                    })
                    .collect(),
                html_link: raw.web_link,
                meeting_link: raw.online_meeting.and_then(|m| m.join_url),
                location: raw.location.and_then(|l| l.display_name).filter(|l| !l.trim().is_empty()),
            })
        })
        .collect())
}

/// Events on the account's default calendar overlapping `[time_min, time_max]`, through
/// `calendarView` (which, unlike `/events`, expands recurring events across the window).
pub async fn list_events_in_window(
    endpoints: &Endpoints,
    access_token: &str,
    account_email: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    let response = reqwest::Client::new()
        .get(&endpoints.microsoft_calendar_view)
        .bearer_auth(access_token)
        .header("Prefer", "outlook.timezone=\"UTC\"")
        .query(&[("startDateTime", time_min.to_rfc3339()), ("endDateTime", time_max.to_rfc3339())])
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Microsoft Calendar: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Microsoft Graph calendarView returned status {}", response.status()));
    }
    let body = response.text().await.map_err(|e| format!("Failed to read Microsoft Calendar response: {e}"))?;
    parse_events(&body, account_email)
}

/// The event best matching a recording's window: the greatest overlap, else the nearest start.
pub fn best_matching_event(
    events: &[CalendarEvent],
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
) -> Option<&CalendarEvent> {
    let overlap_seconds =
        |event: &CalendarEvent| (event.end.min(ended_at) - event.start.max(started_at)).num_seconds().max(0);
    events
        .iter()
        .filter(|event| overlap_seconds(event) > 0)
        .max_by_key(|event| overlap_seconds(event))
        .or_else(|| events.iter().min_by_key(|event| (event.start - started_at).num_seconds().abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_a_graph_calendar_view_response() {
        let body = r#"{"value":[
          {"id":"m1","subject":"Kunde","start":{"dateTime":"2026-10-02T14:30:00.0000000","timeZone":"UTC"},"end":{"dateTime":"2026-10-02T15:00:00.0000000","timeZone":"UTC"},
           "webLink":"https://outlook.office.com/m1","onlineMeeting":{"joinUrl":"https://teams.microsoft.com/l/1"},
           "location":{"displayName":"Room 4"},
           "attendees":[{"emailAddress":{"name":"Me","address":"Me@Corp.com"}},{"emailAddress":{"name":"Bo","address":"bo@corp.com"}}]},
          {"id":"ad","subject":"Away","isAllDay":true,"start":{"dateTime":"2026-10-02T00:00:00.0000000"},"end":{"dateTime":"2026-10-03T00:00:00.0000000"}},
          {"id":"cx","subject":"Cancelled","isCancelled":true,"start":{"dateTime":"2026-10-02T16:00:00.0000000"},"end":{"dateTime":"2026-10-02T17:00:00.0000000"}},
          {"id":"m2","subject":"No link","start":{"dateTime":"2026-10-02T18:00:00.0000000"},"end":{"dateTime":"2026-10-02T18:30:00.0000000"},"onlineMeeting":null,"location":{"displayName":""}}
        ]}"#;
        let events = parse_events(body, "me@corp.com").unwrap();
        assert_eq!(events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["m1", "m2"]);
        assert_eq!(events[0].start.to_rfc3339(), "2026-10-02T14:30:00+00:00");
        assert_eq!(events[0].meeting_link.as_deref(), Some("https://teams.microsoft.com/l/1"));
        assert_eq!(events[0].location.as_deref(), Some("Room 4"));
        assert!(events[0].attendees[0].is_self, "self is matched by email, ignoring case");
        assert!(!events[0].attendees[1].is_self);
        assert_eq!(events[1].meeting_link, None);
        assert_eq!(events[1].location, None);
    }

    #[test]
    fn authorization_url_is_a_public_client_pkce_request() {
        let url = build_authorization_url(&Endpoints::default(), "app-id", IOS_REDIRECT_URI, "chal", "st").unwrap();
        let q: std::collections::HashMap<_, _> = url::Url::parse(&url).unwrap().query_pairs().into_owned().collect();
        assert_eq!(q["redirect_uri"], "skjald://oauth/microsoft");
        assert_eq!(q["response_mode"], "query");
        assert!(q["scope"].contains("offline_access") && q["scope"].contains("Calendars.Read"));
        assert!(!q.contains_key("client_secret"));
    }
}
