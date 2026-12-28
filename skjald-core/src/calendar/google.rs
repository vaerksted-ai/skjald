//! Google Calendar: token exchange and refresh, revoke, the account email, and the events list.
//! Ported from the Tauri crate's `calendar/oauth.rs` and `calendar/client.rs`.

use super::endpoints::Endpoints;
use super::oauth::{TokenResponse, HTTP_TIMEOUT_SECS};
use super::types::{CalendarEvent, EventAttendee};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::time::Duration;

/// Read-only: the feature only reads titles, times and attendees.
pub const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar.events.readonly";
/// Lets the access token call the userinfo endpoint (`fetch_account_email`).
pub const USERINFO_EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";

pub fn build_authorization_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
) -> Result<String, String> {
    let mut url = url::Url::parse(&endpoints.google_auth)
        .map_err(|e| format!("Failed to build Google authorization URL: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", &format!("{CALENDAR_SCOPE} {USERINFO_EMAIL_SCOPE}"))
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", csrf_state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    Ok(url.to_string())
}

/// The authorization URL for signing in to a Skjald account with Google: identity only (`openid email`), no calendar
/// scope, so the consent screen asks for nothing the account does not need. Calendar is a separate, later grant
/// (`build_authorization_url`). `nonce` comes back unchanged inside the ID token.
///
/// It asks for offline access (`access_type=offline`) for one reason: the refresh token that comes back is what lets
/// "Delete account" revoke Skjald's access in the person's Google account (`revoke_token`). It is kept on the device
/// only and never read for anything else. `prompt=consent` is there because Google sends a refresh token only on a
/// consent, so without it a person who had already granted access would get none and could not be revoked.
pub fn build_sign_in_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
    nonce: &str,
) -> Result<String, String> {
    let mut url = url::Url::parse(&endpoints.google_auth)
        .map_err(|e| format!("Failed to build Google authorization URL: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email")
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", csrf_state)
        .append_pair("nonce", nonce)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "select_account consent");
    Ok(url.to_string())
}

async fn post_token(endpoints: &Endpoints, form: Vec<(&str, &str)>, what: &str) -> Result<TokenResponse, String> {
    let response = reqwest::Client::new()
        .post(&endpoints.google_token)
        .form(&form)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google's token endpoint: {e}"))?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("Google token {what} failed ({status}): {body}"));
    }
    response
        .json::<TokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse Google token response: {e}"))
}

/// `client_secret` is `None` for Google's iOS client type (public, PKCE only); desktop's
/// "Desktop app" client sends one.
pub async fn exchange_code_for_tokens(
    endpoints: &Endpoints,
    client_id: &str,
    client_secret: Option<&str>,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, String> {
    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", client_id),
        ("code", code),
        ("code_verifier", code_verifier),
        ("redirect_uri", redirect_uri),
        ("grant_type", "authorization_code"),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }
    post_token(endpoints, form, "exchange").await
}

pub async fn refresh_access_token(
    endpoints: &Endpoints,
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    let mut form: Vec<(&str, &str)> =
        vec![("client_id", client_id), ("refresh_token", refresh_token), ("grant_type", "refresh_token")];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }
    post_token(endpoints, form, "refresh").await
}

/// Best-effort revocation on disconnect or account deletion; callers log and carry on if it fails. `token` can be a
/// refresh or an access token: Google's endpoint takes the token alone, no client id or secret.
pub async fn revoke_token(endpoints: &Endpoints, token: &str) -> Result<(), String> {
    let response = reqwest::Client::new()
        .post(&endpoints.google_revoke)
        .form(&[("token", token)])
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google's revoke endpoint: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Google token revoke returned status {}", response.status()));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
struct UserInfo {
    email: String,
}

pub async fn fetch_account_email(endpoints: &Endpoints, access_token: &str) -> Result<String, String> {
    let response = reqwest::Client::new()
        .get(&endpoints.google_userinfo)
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to fetch Google account info: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Google userinfo request returned status {}", response.status()));
    }
    let info: UserInfo =
        response.json().await.map_err(|e| format!("Failed to parse Google userinfo response: {e}"))?;
    Ok(info.email)
}

/// The reversed-client-id scheme Google's iOS client type uses for its redirect.
pub fn ios_callback_scheme(client_id: &str) -> String {
    format!("com.googleusercontent.apps.{}", client_id.trim_end_matches(".apps.googleusercontent.com"))
}

// MARK: Events

#[derive(Deserialize)]
struct EventsListResponse {
    #[serde(default)]
    items: Vec<RawEvent>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    id: String,
    #[serde(default)]
    summary: String,
    start: RawEventTime,
    end: RawEventTime,
    #[serde(default)]
    attendees: Vec<RawAttendee>,
    #[serde(rename = "htmlLink")]
    html_link: Option<String>,
    #[serde(rename = "hangoutLink")]
    hangout_link: Option<String>,
    #[serde(rename = "conferenceData")]
    conference_data: Option<RawConferenceData>,
    #[serde(default)]
    location: Option<String>,
}

#[derive(Deserialize)]
struct RawConferenceData {
    #[serde(default, rename = "entryPoints")]
    entry_points: Vec<RawEntryPoint>,
}

#[derive(Deserialize)]
struct RawEntryPoint {
    #[serde(rename = "entryPointType")]
    entry_point_type: String,
    uri: Option<String>,
}

#[derive(Deserialize)]
struct RawEventTime {
    // Absent for all-day events (they only carry `date`); those are skipped, having no time window.
    #[serde(rename = "dateTime")]
    date_time: Option<String>,
}

#[derive(Deserialize)]
struct RawAttendee {
    email: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    #[serde(default, rename = "self")]
    is_self: bool,
}

/// Maps an `events.list` response body. All-day events and cancelled ones are left out.
pub fn parse_events(body: &str) -> Result<Vec<CalendarEvent>, String> {
    let parsed: EventsListResponse =
        serde_json::from_str(body).map_err(|e| format!("Failed to parse Google Calendar response: {e}"))?;
    Ok(parsed
        .items
        .into_iter()
        .filter_map(|raw| {
            let start = DateTime::parse_from_rfc3339(raw.start.date_time.as_deref()?).ok()?.with_timezone(&Utc);
            let end = DateTime::parse_from_rfc3339(raw.end.date_time.as_deref()?).ok()?.with_timezone(&Utc);
            // Prefer a conferenceData video entry point (Meet, Zoom, ... from the picker), then the
            // legacy hangoutLink.
            let meeting_link = raw
                .conference_data
                .and_then(|cd| cd.entry_points.into_iter().find(|ep| ep.entry_point_type == "video"))
                .and_then(|ep| ep.uri)
                .or(raw.hangout_link);
            Some(CalendarEvent {
                id: raw.id,
                summary: raw.summary,
                start,
                end,
                attendees: raw
                    .attendees
                    .into_iter()
                    .map(|a| EventAttendee { email: a.email, display_name: a.display_name, is_self: a.is_self })
                    .collect(),
                html_link: raw.html_link,
                meeting_link,
                location: raw.location.filter(|l| !l.trim().is_empty()),
            })
        })
        .collect())
}

/// Events on the connected user's primary calendar overlapping `[time_min, time_max]`.
pub async fn list_events_in_window(
    endpoints: &Endpoints,
    access_token: &str,
    time_min: DateTime<Utc>,
    time_max: DateTime<Utc>,
) -> Result<Vec<CalendarEvent>, String> {
    let response = reqwest::Client::new()
        .get(&endpoints.google_events)
        .bearer_auth(access_token)
        .query(&[
            ("timeMin", time_min.to_rfc3339()),
            ("timeMax", time_max.to_rfc3339()),
            ("singleEvents", "true".to_string()),
            ("orderBy", "startTime".to_string()),
        ])
        .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google Calendar: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Google Calendar API returned status {}", response.status()));
    }
    let body = response.text().await.map_err(|e| format!("Failed to read Google Calendar response: {e}"))?;
    parse_events(&body)
}

/// The event best matching a recording's `[started_at, ended_at]`: the greatest overlap, else the
/// nearest start.
pub fn best_matching_event(
    events: &[CalendarEvent],
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
) -> Option<&CalendarEvent> {
    let overlap_seconds = |event: &CalendarEvent| -> i64 {
        (event.end.min(ended_at) - event.start.max(started_at)).num_seconds().max(0)
    };
    events
        .iter()
        .max_by_key(|event| overlap_seconds(event))
        .filter(|event| overlap_seconds(event) > 0)
        .or_else(|| events.iter().min_by_key(|event| (event.start - started_at).num_seconds().abs()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sign_in_url_asks_for_identity_only_and_carries_the_nonce() {
        let url = super::build_sign_in_url(&super::Endpoints::default(), "cid", "http://127.0.0.1:1/callback", "chal", "st", "nonce-1").unwrap();
        let url = url::Url::parse(&url).unwrap();
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["scope"], "openid email");
        assert_eq!(q["nonce"], "nonce-1");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["access_type"], "offline", "a refresh token is wanted so account deletion can revoke it");
        assert_eq!(q["prompt"], "select_account consent");
    }

    use super::*;

    #[test]
    fn maps_a_google_events_response() {
        let body = r#"{"items":[
          {"id":"e1","summary":"Standup","start":{"dateTime":"2026-10-02T09:00:00+02:00"},"end":{"dateTime":"2026-10-02T09:15:00+02:00"},
           "htmlLink":"https://calendar.google.com/e1","hangoutLink":"https://meet.google.com/old",
           "conferenceData":{"entryPoints":[{"entryPointType":"phone","uri":"tel:123"},{"entryPointType":"video","uri":"https://zoom.us/j/1"}]},
           "location":"  ","attendees":[{"email":"me@x.com","self":true},{"email":"ann@x.com","displayName":"Ann"}]},
          {"id":"allday","summary":"Holiday","start":{"date":"2026-10-02"},"end":{"date":"2026-10-03"}},
          {"id":"e2","start":{"dateTime":"2026-10-02T10:00:00Z"},"end":{"dateTime":"2026-10-02T11:00:00Z"},"hangoutLink":"https://meet.google.com/abc","location":"Room 2"}
        ]}"#;
        let events = parse_events(body).unwrap();
        assert_eq!(events.len(), 2, "the all-day event is skipped");
        assert_eq!(events[0].id, "e1");
        assert_eq!(events[0].start.to_rfc3339(), "2026-10-02T07:00:00+00:00");
        assert_eq!(events[0].meeting_link.as_deref(), Some("https://zoom.us/j/1"), "conferenceData video wins");
        assert_eq!(events[0].location, None, "a blank location is none");
        assert!(events[0].attendees[0].is_self);
        assert_eq!(events[1].meeting_link.as_deref(), Some("https://meet.google.com/abc"));
        assert_eq!(events[1].location.as_deref(), Some("Room 2"));
        assert_eq!(events[1].summary, "");
    }

    #[test]
    fn authorization_url_carries_pkce_and_offline_access() {
        let url = build_authorization_url(&Endpoints::default(), "cid.apps.googleusercontent.com", "com.googleusercontent.apps.cid:/oauth2redirect", "chal", "st").unwrap();
        let parsed = url::Url::parse(&url).unwrap();
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(parsed.host_str(), Some("accounts.google.com"));
        assert_eq!(q["code_challenge"], "chal");
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["state"], "st");
        assert!(q["scope"].contains("calendar.events.readonly") && q["scope"].contains("userinfo.email"));
        assert_eq!(ios_callback_scheme("cid.apps.googleusercontent.com"), "com.googleusercontent.apps.cid");
    }
}
