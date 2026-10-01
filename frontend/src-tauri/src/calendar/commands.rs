use crate::calendar::client::{best_matching_event, list_events_in_window, CalendarEventAttendee};
use crate::calendar::oauth::{
    build_authorization_url, exchange_code_for_tokens, fetch_account_email, generate_csrf_state,
    generate_pkce_pair, refresh_access_token, revoke_token, spawn_callback_listener,
    wait_for_callback,
};
use crate::calendar::state::CalendarOAuthState;
use crate::database::models::GoogleCalendarConnection;
use crate::database::repositories::calendar::CalendarRepository;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::state::AppState;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Runtime, State};

/// Refresh proactively once the access token is within this margin of
/// expiring, rather than waiting for a request to fail.
const TOKEN_REFRESH_MARGIN_SECS: i64 = 120;
/// Padding applied around a recording's `[started_at, ended_at]` window when
/// querying Google Calendar, so an event that started slightly before/after
/// the recording is still considered.
const EVENT_WINDOW_PADDING_MINUTES: i64 = 10;
/// How far ahead to look when listing upcoming events for the home page.
const UPCOMING_EVENTS_WINDOW_DAYS: i64 = 14;
/// Number of upcoming events surfaced on the home page.
const UPCOMING_EVENTS_LIMIT: usize = 3;

/// What the person sees when this build has no Google credentials. The variable name is for
/// whoever built the app, so it goes to the log, not the toast.
const GOOGLE_UNAVAILABLE: &str = "Google Calendar isn't available in this version of Skjald.";

fn missing_client_id() -> String {
    log::warn!("Google Calendar: SKJALD_GOOGLE_CLIENT_ID is not set");
    GOOGLE_UNAVAILABLE.to_string()
}

fn missing_client_secret() -> String {
    log::warn!("Google Calendar: SKJALD_GOOGLE_CLIENT_SECRET is not set");
    GOOGLE_UNAVAILABLE.to_string()
}

#[derive(Serialize)]
pub struct CalendarConnectionStatus {
    pub email: String,
    pub connected_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct CalendarAttendee {
    pub name: String,
    pub email: String,
}

#[derive(Serialize)]
pub struct CalendarAttendeeSuggestions {
    pub event_summary: String,
    pub attendees: Vec<CalendarAttendee>,
    /// The connected account's own name/email on this event, if the API returned
    /// one -- lets callers auto-label the local user's "Me" speaker without
    /// guessing, since there's no ambiguity about who "self" is.
    pub self_attendee: Option<CalendarAttendee>,
}

#[tauri::command]
pub async fn api_get_calendar_connection_status(
    state: State<'_, AppState>,
) -> Result<Option<CalendarConnectionStatus>, String> {
    let pool = state.db_manager.pool();

    let connection = CalendarRepository::get_connection(pool)
        .await
        .map_err(|e| format!("Failed to load calendar connection: {}", e))?;

    Ok(connection.map(|c| CalendarConnectionStatus {
        email: c.google_account_email,
        connected_at: c.connected_at,
    }))
}

/// Runs the full Authorization Code + PKCE flow: starts a one-shot loopback
/// listener, opens Google's consent screen in the system browser, awaits the
/// redirect, exchanges the code for tokens, and stores the connection.
/// Returns the connected account's email on success.
#[tauri::command]
pub async fn api_connect_google_calendar<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    oauth_state: State<'_, CalendarOAuthState>,
) -> Result<String, String> {
    let _guard = oauth_state.try_lock()?;

    connect_google_calendar_flow(&app, &state).await.map_err(|e| {
        log::error!("Google Calendar connect flow failed: {}", e);
        e
    })
}

async fn connect_google_calendar_flow<R: Runtime>(
    app: &AppHandle<R>,
    state: &State<'_, AppState>,
) -> Result<String, String> {
    let pkce = generate_pkce_pair();
    let csrf_state = generate_csrf_state();

    // iOS: the loopback-listener flow below relies on the app continuing to run while
    // backgrounded (Safari takes the foreground), which iOS does not allow for long -- see
    // ASWebAuthenticationSession in plugins/tauri-plugin-web-auth instead, which keeps the
    // sign-in in a modal sheet inside the app's own process.
    #[cfg(target_os = "ios")]
    let (client_id, code, redirect_uri) = {
        use crate::calendar::oauth::{extract_oauth_code, ios_callback_scheme, ios_client_id};

        let client_id = ios_client_id()?;
        let callback_scheme = ios_callback_scheme(&client_id);
        let redirect_uri = format!("{}:/oauth2redirect", callback_scheme);
        let auth_url =
            build_authorization_url(&client_id, &redirect_uri, &pkce.challenge, &csrf_state)?;

        let app_for_auth = app.clone();
        let callback_url = tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_web_auth::WebAuthExt::web_auth(&app_for_auth)
                .authenticate(auth_url, callback_scheme)
        })
        .await
        .map_err(|e| format!("Google sign-in task panicked: {}", e))?
        .map_err(|e| format!("Google sign-in failed: {}", e))?;

        let code = extract_oauth_code(&callback_url, &csrf_state)?;
        (client_id, code, redirect_uri)
    };

    #[cfg(not(target_os = "ios"))]
    let (client_id, code, redirect_uri) = {
        let client_id =
            std::env::var("SKJALD_GOOGLE_CLIENT_ID").map_err(|_| missing_client_id())?;

        let (port, callback_rx, listener_handle) = spawn_callback_listener(csrf_state.clone())
            .await
            .map_err(|e| format!("Failed to start local OAuth listener: {}", e))?;

        let redirect_uri = format!("http://127.0.0.1:{}/callback", port);
        let auth_url =
            build_authorization_url(&client_id, &redirect_uri, &pkce.challenge, &csrf_state)?;

        crate::api::open_external_url(app.clone(), auth_url)
            .await
            .map_err(|e| format!("Failed to open browser for Google sign-in: {}", e))?;

        let code = wait_for_callback(callback_rx, listener_handle).await?;
        (client_id, code, redirect_uri)
    };

    #[cfg(target_os = "ios")]
    let client_secret: Option<String> = None;
    #[cfg(not(target_os = "ios"))]
    let client_secret: Option<String> =
        Some(std::env::var("SKJALD_GOOGLE_CLIENT_SECRET").map_err(|_| missing_client_secret())?);

    let tokens = exchange_code_for_tokens(
        &client_id,
        client_secret.as_deref(),
        &code,
        &pkce.verifier,
        &redirect_uri,
    )
    .await?;

    let refresh_token = tokens
        .refresh_token
        .clone()
        .ok_or_else(|| "Google did not return a refresh token. Please try connecting again.".to_string())?;

    let email = fetch_account_email(&tokens.access_token).await?;

    let pool = state.db_manager.pool();
    let expires_at = Utc::now() + ChronoDuration::seconds(tokens.expires_in);
    CalendarRepository::upsert_connection(
        pool,
        &email,
        &tokens.access_token,
        &refresh_token,
        expires_at,
        &tokens.scope,
    )
    .await
    .map_err(|e| format!("Failed to store calendar connection: {}", e))?;

    let _ = app.emit("calendar-connected", &email);

    Ok(email)
}

#[tauri::command]
pub async fn api_disconnect_google_calendar(state: State<'_, AppState>) -> Result<(), String> {
    let pool = state.db_manager.pool();

    if let Some(connection) = CalendarRepository::get_connection(pool)
        .await
        .map_err(|e| format!("Failed to load calendar connection: {}", e))?
    {
        if let Err(e) = revoke_token(&connection.access_token).await {
            log::warn!("Failed to revoke Google Calendar token on disconnect: {}", e);
        }
    }

    CalendarRepository::delete_connection(pool)
        .await
        .map_err(|e| format!("Failed to remove calendar connection: {}", e))?;

    Ok(())
}

/// Returns calendar-attendee suggestions for a meeting, or `None` whenever
/// there's simply nothing to suggest (not connected, legacy meeting with no
/// recorded time window, or no matching event) -- never surfaced as an error
/// to the user, since this is a best-effort convenience, not a required flow.
#[tauri::command]
pub async fn api_get_calendar_attendee_suggestions(
    state: State<'_, AppState>,
    meeting_id: String,
) -> Result<Option<CalendarAttendeeSuggestions>, String> {
    let pool = state.db_manager.pool();

    let Some(meeting) = MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .map_err(|e| format!("Failed to load meeting: {}", e))?
    else {
        return Ok(None);
    };

    let (Some(started_at), Some(ended_at)) = (meeting.started_at, meeting.ended_at) else {
        return Ok(None);
    };

    let Ok(started_at) = DateTime::parse_from_rfc3339(&started_at) else {
        return Ok(None);
    };
    let Ok(ended_at) = DateTime::parse_from_rfc3339(&ended_at) else {
        return Ok(None);
    };
    let started_at = started_at.with_timezone(&Utc);
    let ended_at = ended_at.with_timezone(&Utc);

    let Some(connection) = CalendarRepository::get_connection(pool)
        .await
        .map_err(|e| format!("Failed to load calendar connection: {}", e))?
    else {
        return Ok(None);
    };

    let access_token = get_valid_access_token(pool, connection).await?;

    let window_pad = ChronoDuration::minutes(EVENT_WINDOW_PADDING_MINUTES);
    let events =
        list_events_in_window(&access_token, started_at - window_pad, ended_at + window_pad)
            .await?;

    let Some(event) = best_matching_event(&events, started_at, ended_at) else {
        return Ok(None);
    };

    let to_attendee = |a: &CalendarEventAttendee| CalendarAttendee {
        name: a
            .display_name
            .clone()
            .unwrap_or_else(|| a.email.split('@').next().unwrap_or(&a.email).to_string()),
        email: a.email.clone(),
    };

    let attendees: Vec<CalendarAttendee> = event
        .attendees
        .iter()
        .filter(|a| !a.is_self)
        .map(to_attendee)
        .collect();
    let self_attendee = event.attendees.iter().find(|a| a.is_self).map(to_attendee);

    if attendees.is_empty() && self_attendee.is_none() {
        return Ok(None);
    }

    Ok(Some(CalendarAttendeeSuggestions {
        event_summary: event.summary.clone(),
        attendees,
        self_attendee,
    }))
}

/// Returns a valid (non-expired) access token for `connection`, refreshing
/// and persisting a new one first if it's within `TOKEN_REFRESH_MARGIN_SECS`
/// of expiring.
async fn get_valid_access_token(
    pool: &SqlitePool,
    connection: GoogleCalendarConnection,
) -> Result<String, String> {
    if connection.token_expires_at
        <= Utc::now() + ChronoDuration::seconds(TOKEN_REFRESH_MARGIN_SECS)
    {
        #[cfg(target_os = "ios")]
        let (client_id, client_secret): (String, Option<String>) =
            (crate::calendar::oauth::ios_client_id()?, None);
        #[cfg(not(target_os = "ios"))]
        let (client_id, client_secret): (String, Option<String>) = (
            std::env::var("SKJALD_GOOGLE_CLIENT_ID").map_err(|_| missing_client_id())?,
            Some(
                std::env::var("SKJALD_GOOGLE_CLIENT_SECRET")
                    .map_err(|_| missing_client_secret())?,
            ),
        );

        let tokens =
            refresh_access_token(&client_id, client_secret.as_deref(), &connection.refresh_token)
                .await?;
        let expires_at = Utc::now() + ChronoDuration::seconds(tokens.expires_in);
        CalendarRepository::update_access_token(pool, &tokens.access_token, expires_at)
            .await
            .map_err(|e| format!("Failed to persist refreshed calendar token: {}", e))?;
        Ok(tokens.access_token)
    } else {
        Ok(connection.access_token)
    }
}

#[derive(Serialize)]
pub struct UpcomingCalendarEvent {
    /// The provider's event id; with `source`, a stable identity for the event.
    pub id: String,
    /// "google".
    pub source: &'static str,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// "View" link -- the event's page in Google Calendar.
    pub calendar_link: Option<String>,
    /// "Join" link -- the video call, if the event has one.
    pub meeting_link: Option<String>,
    pub location: Option<String>,
    /// Other attendees' names (the user excluded), for suggesting a tag.
    pub attendees: Vec<String>,
}

/// Lists the next `limit` events (default `UPCOMING_EVENTS_LIMIT`, the home page's teaser
/// size) on the connected user's calendar. Returns an empty list (rather than an error) when
/// no calendar is connected, so callers can render the same "not connected" state as
/// `api_get_calendar_connection_status`.
#[tauri::command]
pub async fn api_get_upcoming_calendar_events(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<UpcomingCalendarEvent>, String> {
    let pool = state.db_manager.pool();

    let Some(connection) = CalendarRepository::get_connection(pool)
        .await
        .map_err(|e| format!("Failed to load calendar connection: {}", e))?
    else {
        return Ok(Vec::new());
    };

    let access_token = get_valid_access_token(pool, connection).await?;

    let now = Utc::now();
    let window_end = now + ChronoDuration::days(UPCOMING_EVENTS_WINDOW_DAYS);
    let events = list_events_in_window(&access_token, now, window_end).await?;

    Ok(events
        .into_iter()
        .filter(|event| event.end > now)
        .take(limit.unwrap_or(UPCOMING_EVENTS_LIMIT))
        .map(|event| UpcomingCalendarEvent {
            id: event.id,
            source: "google",
            summary: event.summary,
            start: event.start,
            end: event.end,
            calendar_link: event.html_link,
            meeting_link: event.meeting_link,
            location: event.location,
            attendees: event
                .attendees
                .into_iter()
                .filter(|a| !a.is_self)
                .map(|a| a.display_name.filter(|n| !n.trim().is_empty()).unwrap_or(a.email))
                .collect(),
        })
        .collect())
}
