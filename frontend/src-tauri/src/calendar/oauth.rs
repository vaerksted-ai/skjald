use axum::extract::Query;
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, Mutex};
use tokio_util::sync::CancellationToken;

/// Read-only Calendar scope -- this feature only ever reads event
/// titles/times/attendees, never writes.
pub const CALENDAR_SCOPE: &str = "https://www.googleapis.com/auth/calendar.events.readonly";

/// Identity scope needed so the resulting access token is authorized to
/// call Google's userinfo endpoint (`fetch_account_email`) -- without it,
/// that request comes back 401 "Login Required" even though the calendar
/// scope itself was granted.
pub const USERINFO_EMAIL_SCOPE: &str = "https://www.googleapis.com/auth/userinfo.email";

const CALLBACK_TIMEOUT_SECS: u64 = 180;

pub struct PkcePair {
    pub verifier: String,
    pub challenge: String,
}

/// Generates a PKCE `code_verifier`/`code_challenge` pair (RFC 7636, S256).
pub fn generate_pkce_pair() -> PkcePair {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let verifier = URL_SAFE_NO_PAD.encode(bytes);

    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());

    PkcePair { verifier, challenge }
}

/// Generates an opaque CSRF token for the OAuth `state` parameter.
pub fn generate_csrf_state() -> String {
    let mut bytes = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn build_authorization_url(
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
) -> Result<String, String> {
    let mut url = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
        .map_err(|e| format!("Failed to build Google authorization URL: {}", e))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair(
            "scope",
            &format!("{} {}", CALENDAR_SCOPE, USERINFO_EMAIL_SCOPE),
        )
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", csrf_state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    Ok(url.to_string())
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

const SUCCESS_HTML: &str = "<html><body><h3>Skjald is connected to Google Calendar.</h3><p>You can close this window.</p></body></html>";
const FAILURE_HTML: &str = "<html><body><h3>Google Calendar connection failed.</h3><p>You can close this window and try again in Skjald.</p></body></html>";

/// Binds a one-shot loopback HTTP listener on an OS-assigned port with a
/// single `/callback` route, mirroring `local_api::server::spawn`'s
/// bind-before-return pattern. Serves exactly one request (Google's OAuth
/// redirect), validates `state` for CSRF, then shuts itself down.
pub async fn spawn_callback_listener(
    expected_state: String,
) -> std::io::Result<(
    u16,
    oneshot::Receiver<Result<String, String>>,
    tauri::async_runtime::JoinHandle<()>,
)> {
    let (result_tx, result_rx) = oneshot::channel::<Result<String, String>>();
    let result_tx = Arc::new(Mutex::new(Some(result_tx)));
    let cancel = CancellationToken::new();
    let cancel_for_handler = cancel.clone();

    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let port = listener.local_addr()?.port();

    let router = Router::new().route(
        "/callback",
        get(move |Query(params): Query<CallbackQuery>| {
            let result_tx = result_tx.clone();
            let cancel = cancel_for_handler.clone();
            let expected_state = expected_state.clone();
            async move {
                let outcome = if let Some(err) = params.error {
                    Err(format!("Google returned an error: {}", err))
                } else if params.state.as_deref() != Some(expected_state.as_str()) {
                    Err("OAuth state mismatch -- possible CSRF, please try again".to_string())
                } else if let Some(code) = params.code {
                    Ok(code)
                } else {
                    Err("Callback missing an authorization code".to_string())
                };

                let is_ok = outcome.is_ok();
                if let Some(sender) = result_tx.lock().await.take() {
                    let _ = sender.send(outcome);
                }
                cancel.cancel();

                Html(if is_ok { SUCCESS_HTML } else { FAILURE_HTML })
            }
        }),
    );

    let handle = tauri::async_runtime::spawn(async move {
        let result = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                cancel.cancelled().await;
            })
            .await;
        if let Err(e) = result {
            log::error!("Calendar OAuth loopback listener error: {}", e);
        }
    });

    Ok((port, result_rx, handle))
}

/// Awaits the loopback callback with a timeout so a user who closes the
/// consent-screen tab without finishing doesn't hang the app forever.
pub async fn wait_for_callback(
    result_rx: oneshot::Receiver<Result<String, String>>,
    listener_handle: tauri::async_runtime::JoinHandle<()>,
) -> Result<String, String> {
    match tokio::time::timeout(Duration::from_secs(CALLBACK_TIMEOUT_SECS), result_rx).await {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(_)) => Err("Calendar OAuth callback channel closed unexpectedly".to_string()),
        Err(_) => {
            listener_handle.abort();
            Err("Timed out waiting for Google sign-in -- the browser tab may have been closed"
                .to_string())
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    pub expires_in: i64,
    #[serde(default)]
    pub scope: String,
}

pub async fn exchange_code_for_tokens(
    client_id: &str,
    // `None` on iOS: Google's "iOS" OAuth client type is a public/PKCE-only client and has
    // no secret at all, unlike desktop's "Desktop app" client type.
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

    let client = reqwest::Client::new();
    let response = client
        .post("https://oauth2.googleapis.com/token")
        .form(&form)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google's token endpoint: {}", e))?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Google token exchange failed ({}): {}",
            status, body
        ));
    }

    response
        .json::<TokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse Google token response: {}", e))
}

pub async fn refresh_access_token(
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    let mut form: Vec<(&str, &str)> = vec![
        ("client_id", client_id),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }

    let client = reqwest::Client::new();
    let response = client
        .post("https://oauth2.googleapis.com/token")
        .form(&form)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google's token endpoint: {}", e))?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!(
            "Google token refresh failed ({}): {}",
            status, body
        ));
    }

    response
        .json::<TokenResponse>()
        .await
        .map_err(|e| format!("Failed to parse Google token response: {}", e))
}

/// Best-effort token revocation on disconnect. Callers should log and
/// continue on error rather than block deleting the local connection row.
pub async fn revoke_token(token: &str) -> Result<(), String> {
    let client = reqwest::Client::new();
    let response = client
        .post("https://oauth2.googleapis.com/revoke")
        .form(&[("token", token)])
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Google's revoke endpoint: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Google token revoke returned status {}",
            response.status()
        ));
    }

    Ok(())
}

#[derive(Debug, Deserialize)]
struct UserInfo {
    email: String,
}

pub async fn fetch_account_email(access_token: &str) -> Result<String, String> {
    let client = reqwest::Client::new();
    let response = client
        .get("https://www.googleapis.com/oauth2/v2/userinfo")
        .bearer_auth(access_token)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("Failed to fetch Google account info: {}", e))?;

    if !response.status().is_success() {
        return Err(format!(
            "Google userinfo request returned status {}",
            response.status()
        ));
    }

    let info: UserInfo = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse Google userinfo response: {}", e))?;

    Ok(info.email)
}

/// Google's "Desktop app" OAuth client type (used by SKJALD_GOOGLE_CLIENT_ID/
/// SKJALD_GOOGLE_CLIENT_SECRET on desktop) only supports loopback redirect URIs, not custom
/// URL schemes -- iOS needs its own "iOS" type client (public, no secret) registered in
/// Google Cloud Console, and its client ID is deployment-specific (this codebase is
/// multi-tenant), so it can't be a constant in source the way a single-tenant value could be.
///
/// `std::env::var` can't read it at runtime, though, the way desktop does: an iOS app is
/// launched by springboard/devicectl, never a shell, so it has no environment to inherit at
/// all. The value has to be baked in at *compile* time instead, via `option_env!`. That still
/// needs to reach the `cargo build` inside `tauri ios build`, which is its own problem -- per
/// the documented gotcha on the "Build Rust Code" phase in gen/apple/project.yml, arbitrary
/// `export`s in the shell that invokes `tauri ios build` are dropped before xcodebuild even
/// launches, so they never reach this phase either. That phase's existing ORT_LIB_LOCATION
/// handling sidesteps the exact same problem by not relying on inherited env at all: it reads
/// a value in from somewhere else (there, a fetch script) and exports it fresh, within its own
/// script, right before invoking the Rust build. `SKJALD_GOOGLE_IOS_CLIENT_ID` does the same,
/// sourced from `frontend/src-tauri/ios-secrets.env` (gitignored, one per deployment/dev
/// machine) - see that file and the phase in project.yml for the other half of this.
#[cfg(target_os = "ios")]
pub fn ios_client_id() -> Result<String, String> {
    option_env!("SKJALD_GOOGLE_IOS_CLIENT_ID")
        .map(str::to_string)
        .ok_or_else(|| {
            // The detail is for whoever built the app; the person gets the plain line.
            log::warn!(
                "Google Calendar: SKJALD_GOOGLE_IOS_CLIENT_ID is not set \
                 (frontend/src-tauri/ios-secrets.env)"
            );
            "Google Calendar isn't available in this version of Skjald.".to_string()
        })
}

/// Google's iOS OAuth clients use a redirect URI of `com.googleusercontent.apps.<id>:/...`,
/// where `<id>` is the client ID with its `.apps.googleusercontent.com` suffix stripped -- a
/// fixed, documented transformation, not something that needs its own separate config value.
#[cfg(target_os = "ios")]
pub fn ios_callback_scheme(client_id: &str) -> String {
    format!(
        "com.googleusercontent.apps.{}",
        client_id.trim_end_matches(".apps.googleusercontent.com")
    )
}

/// Parses `code`/`state`/`error` out of an OAuth redirect URL and validates the CSRF
/// `state`, mirroring `spawn_callback_listener`'s `CallbackQuery` handling above -- used by
/// the iOS ASWebAuthenticationSession path, which gets the full redirect URL back directly
/// from the plugin instead of receiving it as an HTTP request on a loopback listener.
#[cfg(target_os = "ios")]
pub fn extract_oauth_code(callback_url: &str, expected_state: &str) -> Result<String, String> {
    let url = url::Url::parse(callback_url)
        .map_err(|e| format!("Failed to parse Google OAuth callback URL: {}", e))?;
    let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        return Err(format!("Google returned an error: {}", err));
    }
    if params.get("state").map(String::as_str) != Some(expected_state) {
        return Err("OAuth state mismatch -- possible CSRF, please try again".to_string());
    }
    params
        .get("code")
        .cloned()
        .ok_or_else(|| "Callback missing an authorization code".to_string())
}
