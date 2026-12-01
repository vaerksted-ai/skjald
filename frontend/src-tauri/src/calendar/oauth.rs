use axum::extract::Query;
use axum::response::Html;
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{oneshot, Mutex};
use tokio_util::sync::CancellationToken;

pub use skjald_core::calendar::google::{CALENDAR_SCOPE, USERINFO_EMAIL_SCOPE};
pub use skjald_core::calendar::oauth::{generate_csrf_state, generate_pkce_pair, PkcePair, TokenResponse};

use skjald_core::calendar::Endpoints;

const CALLBACK_TIMEOUT_SECS: u64 = 180;

pub fn build_authorization_url(
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
) -> Result<String, String> {
    skjald_core::calendar::google::build_authorization_url(
        &Endpoints::default(),
        client_id,
        redirect_uri,
        code_challenge,
        csrf_state,
    )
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
    spawn_callback_listener_with_pages(expected_state, SUCCESS_HTML, FAILURE_HTML).await
}

/// [`spawn_callback_listener`] with its own wording for the page the browser lands on (the account sign-in is not
/// "connected to Google Calendar").
pub async fn spawn_callback_listener_with_pages(
    expected_state: String,
    success_html: &'static str,
    failure_html: &'static str,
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

                Html(if is_ok { success_html } else { failure_html })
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

pub async fn exchange_code_for_tokens(
    client_id: &str,
    // `None` on iOS: Google's "iOS" OAuth client type is a public/PKCE-only client and has
    // no secret at all, unlike desktop's "Desktop app" client type.
    client_secret: Option<&str>,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, String> {
    skjald_core::calendar::google::exchange_code_for_tokens(
        &Endpoints::default(),
        client_id,
        client_secret,
        code,
        code_verifier,
        redirect_uri,
    )
    .await
}

pub async fn refresh_access_token(
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    skjald_core::calendar::google::refresh_access_token(&Endpoints::default(), client_id, client_secret, refresh_token)
        .await
}

/// Best-effort token revocation on disconnect. Callers should log and
/// continue on error rather than block deleting the local connection row.
pub async fn revoke_token(token: &str) -> Result<(), String> {
    skjald_core::calendar::google::revoke_token(&Endpoints::default(), token).await
}

pub async fn fetch_account_email(access_token: &str) -> Result<String, String> {
    skjald_core::calendar::google::fetch_account_email(&Endpoints::default(), access_token).await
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
