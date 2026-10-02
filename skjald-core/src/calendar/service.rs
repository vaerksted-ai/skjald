//! Connect, disconnect, keep the token fresh, and list upcoming events: what the settings page and
//! Home need, over the provider modules and the token store.
//!
//! The sign-in is two calls because the browser sheet belongs to the host: `begin_sign_in` makes
//! the PKCE pair and the URL, the host shows it and gets the redirect URL back, `complete_sign_in`
//! checks it and trades the code for tokens.

use super::endpoints::Endpoints;
use super::merge::merge_duplicate_events;
use super::types::{ConnectionStatus, Provider, UpcomingEvent};
use super::{google, microsoft, oauth, store};
use chrono::{DateTime, Duration, Utc};
use once_cell::sync::Lazy;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Mutex;

/// Refresh once the access token is this close to expiring, rather than waiting for a request to fail.
pub const TOKEN_REFRESH_MARGIN_SECS: i64 = 120;
/// How far ahead Home looks.
pub const UPCOMING_WINDOW_DAYS: i64 = 14;
/// A sign-in that is not completed within this is forgotten.
const FLOW_LIFETIME_MINUTES: i64 = 15;

/// The OAuth client ids of this build. They are per deployment and never in source: the Tauri app
/// reads them from the environment (`SKJALD_GOOGLE_CLIENT_ID`, `SKJALD_GOOGLE_CLIENT_SECRET`,
/// `SKJALD_MICROSOFT_CLIENT_ID`; on iOS from `frontend/src-tauri/ios-secrets.env` at build time) and
/// the native app from the same file, written into its Info.plist by a build phase.
#[derive(Debug, Clone, Default)]
pub struct ClientIds {
    pub google_client_id: Option<String>,
    /// Desktop's "Desktop app" client has one; Google's iOS client type has none.
    pub google_client_secret: Option<String>,
    pub microsoft_client_id: Option<String>,
}

impl ClientIds {
    fn client_id(&self, provider: Provider) -> Result<&str, String> {
        let id = match provider {
            Provider::Google => self.google_client_id.as_deref(),
            Provider::Microsoft => self.microsoft_client_id.as_deref(),
        };
        id.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
            // The detail is for whoever built the app; the person gets the plain line.
            log::warn!("{}: no OAuth client id in this build", provider.label());
            match provider {
                Provider::Google => "Google Calendar isn't available in this version of Skjald.".to_string(),
                Provider::Microsoft => "Microsoft Outlook Calendar isn't available in this version of Skjald.".to_string(),
            }
        })
    }

    /// Whether this build can sign in to `provider` at all.
    pub fn is_configured(&self, provider: Provider) -> bool {
        self.client_id(provider).is_ok()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SignInRequest {
    /// Pass back to `complete_sign_in`.
    pub flow_id: String,
    pub auth_url: String,
    /// The URL scheme the redirect comes back on (`ASWebAuthenticationSession`'s callback scheme).
    pub callback_scheme: String,
}

struct PendingFlow {
    provider: Provider,
    verifier: String,
    state: String,
    redirect_uri: String,
    created: DateTime<Utc>,
}

static PENDING: Lazy<Mutex<HashMap<String, PendingFlow>>> = Lazy::new(|| Mutex::new(HashMap::new()));

/// Starts a sign-in: the PKCE pair, the CSRF state and the provider's authorization URL, for a
/// host that shows the page itself (iOS). The redirect is the app's own scheme.
pub fn begin_sign_in(provider: Provider, ids: &ClientIds, endpoints: &Endpoints) -> Result<SignInRequest, String> {
    let client_id = ids.client_id(provider)?;
    let pkce = oauth::generate_pkce_pair();
    let state = oauth::generate_csrf_state();
    let (redirect_uri, callback_scheme, auth_url) = match provider {
        Provider::Google => {
            let scheme = google::ios_callback_scheme(client_id);
            let redirect = format!("{scheme}:/oauth2redirect");
            let url = google::build_authorization_url(endpoints, client_id, &redirect, &pkce.challenge, &state)?;
            (redirect, scheme, url)
        }
        Provider::Microsoft => {
            let redirect = microsoft::IOS_REDIRECT_URI.to_string();
            let url = microsoft::build_authorization_url(endpoints, client_id, &redirect, &pkce.challenge, &state)?;
            (redirect, microsoft::IOS_CALLBACK_SCHEME.to_string(), url)
        }
    };
    let flow_id = oauth::generate_csrf_state();
    let now = Utc::now();
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.retain(|_, f| now - f.created < Duration::minutes(FLOW_LIFETIME_MINUTES));
    pending.insert(
        flow_id.clone(),
        PendingFlow { provider, verifier: pkce.verifier, state, redirect_uri, created: now },
    );
    Ok(SignInRequest { flow_id, auth_url, callback_scheme })
}

/// Drops a sign-in the person closed.
pub fn cancel_sign_in(flow_id: &str) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).remove(flow_id);
}

/// Finishes a sign-in with the redirect URL the browser sheet returned: checks the CSRF state,
/// trades the code for tokens, reads the account's email and stores the connection. Returns the email.
pub async fn complete_sign_in(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    ids: &ClientIds,
    flow_id: &str,
    callback_url: &str,
) -> Result<String, String> {
    let flow = PENDING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(flow_id)
        .ok_or_else(|| "That sign-in has expired. Please try again.".to_string())?;
    let provider = flow.provider;
    let name = if provider == Provider::Google { "Google" } else { "Microsoft" };
    let code = oauth::extract_oauth_code(callback_url, &flow.state, name)?;
    let client_id = ids.client_id(provider)?;

    let (tokens, email) = match provider {
        Provider::Google => {
            let tokens = google::exchange_code_for_tokens(
                endpoints,
                client_id,
                ids.google_client_secret.as_deref(),
                &code,
                &flow.verifier,
                &flow.redirect_uri,
            )
            .await?;
            let email = google::fetch_account_email(endpoints, &tokens.access_token).await?;
            (tokens, email)
        }
        Provider::Microsoft => {
            let tokens =
                microsoft::exchange_code_for_tokens(endpoints, client_id, &code, &flow.verifier, &flow.redirect_uri)
                    .await?;
            let email = microsoft::fetch_account_email(endpoints, &tokens.access_token).await?;
            (tokens, email)
        }
    };
    store_tokens(pool, provider, &email, tokens).await?;
    Ok(email)
}

/// Stores a finished sign-in. Without a refresh token the connection would die within the hour.
pub async fn store_tokens(
    pool: &SqlitePool,
    provider: Provider,
    email: &str,
    tokens: oauth::TokenResponse,
) -> Result<(), String> {
    let name = if provider == Provider::Google { "Google" } else { "Microsoft" };
    let refresh = tokens
        .refresh_token
        .clone()
        .ok_or_else(|| format!("{name} did not return a refresh token. Please try connecting again."))?;
    let expires_at = Utc::now() + Duration::seconds(tokens.expires_in);
    store::upsert_connection(pool, provider, email, &tokens.access_token, &refresh, expires_at, &tokens.scope)
        .await
        .map_err(|e| format!("Failed to store calendar connection: {e}"))
}

pub async fn status(pool: &SqlitePool, provider: Provider) -> Result<Option<ConnectionStatus>, String> {
    store::get_connection(pool, provider)
        .await
        .map(|c| c.map(|c| ConnectionStatus { email: c.email, connected_at: c.connected_at }))
        .map_err(|e| format!("Failed to load calendar connection: {e}"))
}

/// Removes the stored connection. Google's token is revoked first, best effort; Microsoft has no
/// revoke call for public clients, so its disconnect is local only.
pub async fn disconnect(pool: &SqlitePool, endpoints: &Endpoints, provider: Provider) -> Result<(), String> {
    if provider == Provider::Google {
        if let Some(c) = store::get_connection(pool, provider)
            .await
            .map_err(|e| format!("Failed to load calendar connection: {e}"))?
        {
            if let Err(e) = google::revoke_token(endpoints, &c.access_token).await {
                log::warn!("Failed to revoke Google Calendar token on disconnect: {e}");
            }
        }
    }
    store::delete_connection(pool, provider)
        .await
        .map_err(|e| format!("Failed to remove calendar connection: {e}"))
}

/// A valid access token and the account's email, refreshing (and saving) first when the stored
/// token is within `TOKEN_REFRESH_MARGIN_SECS` of expiring. `None` when not connected.
pub async fn valid_access_token(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    ids: &ClientIds,
    provider: Provider,
) -> Result<Option<(String, String)>, String> {
    let Some(c) = store::get_connection(pool, provider)
        .await
        .map_err(|e| format!("Failed to load calendar connection: {e}"))?
    else {
        return Ok(None);
    };
    if c.token_expires_at > Utc::now() + Duration::seconds(TOKEN_REFRESH_MARGIN_SECS) {
        return Ok(Some((c.access_token, c.email)));
    }
    let client_id = ids.client_id(provider)?;
    let tokens = match provider {
        Provider::Google => {
            google::refresh_access_token(endpoints, client_id, ids.google_client_secret.as_deref(), &c.refresh_token)
                .await?
        }
        Provider::Microsoft => microsoft::refresh_access_token(endpoints, client_id, &c.refresh_token).await?,
    };
    let expires_at = Utc::now() + Duration::seconds(tokens.expires_in);
    store::update_access_token(pool, provider, &tokens.access_token, expires_at)
        .await
        .map_err(|e| format!("Failed to persist refreshed calendar token: {e}"))?;
    Ok(Some((tokens.access_token, c.email)))
}

/// One provider's upcoming events (ending after `now`, up to `UPCOMING_WINDOW_DAYS` ahead).
/// Empty when not connected.
pub async fn provider_events(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    ids: &ClientIds,
    provider: Provider,
    now: DateTime<Utc>,
) -> Result<Vec<UpcomingEvent>, String> {
    let Some((token, email)) = valid_access_token(pool, endpoints, ids, provider).await? else {
        return Ok(Vec::new());
    };
    let window_end = now + Duration::days(UPCOMING_WINDOW_DAYS);
    let events = match provider {
        Provider::Google => google::list_events_in_window(endpoints, &token, now, window_end).await?,
        Provider::Microsoft => microsoft::list_events_in_window(endpoints, &token, &email, now, window_end).await?,
    };
    Ok(events
        .into_iter()
        .filter(|e| e.end > now)
        .map(|e| UpcomingEvent::from_event(e, provider))
        .collect())
}

#[derive(Debug, Default)]
pub struct UpcomingResult {
    /// Both providers, each meeting once, soonest first.
    pub events: Vec<UpcomingEvent>,
    /// A provider that failed adds nothing to `events`; why, for the log.
    pub failures: Vec<(Provider, String)>,
}

/// The connected providers' upcoming events, merged with the duplicate rule, soonest first, at
/// most `limit`. A provider that fails or is not connected adds nothing.
pub async fn upcoming_events(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    ids: &ClientIds,
    now: DateTime<Utc>,
    limit: usize,
) -> UpcomingResult {
    let (google, microsoft) = tokio::join!(
        provider_events(pool, endpoints, ids, Provider::Google, now),
        provider_events(pool, endpoints, ids, Provider::Microsoft, now),
    );
    let mut result = UpcomingResult::default();
    let mut all = Vec::new();
    for (provider, outcome) in [(Provider::Google, google), (Provider::Microsoft, microsoft)] {
        match outcome {
            Ok(events) => all.extend(events),
            Err(e) => {
                log::warn!("{} events unavailable: {e}", provider.label());
                result.failures.push((provider, e));
            }
        }
    }
    let mut merged = merge_duplicate_events(all);
    merged.sort_by_key(|e| e.start);
    merged.truncate(limit);
    result.events = merged;
    result
}

/// `upcoming_events` as of now.
pub async fn upcoming_events_now(
    pool: &SqlitePool,
    endpoints: &Endpoints,
    ids: &ClientIds,
    limit: usize,
) -> UpcomingResult {
    upcoming_events(pool, endpoints, ids, Utc::now(), limit).await
}
