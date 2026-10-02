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

pub use skjald_core::calendar::microsoft::CALENDAR_SCOPES;
pub use skjald_core::calendar::oauth::{generate_csrf_state, generate_pkce_pair, PkcePair, TokenResponse};

use skjald_core::calendar::Endpoints;

const CALLBACK_TIMEOUT_SECS: u64 = 180;

pub fn build_authorization_url(
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    csrf_state: &str,
) -> Result<String, String> {
    skjald_core::calendar::microsoft::build_authorization_url(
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

const SUCCESS_HTML: &str = "<html><body><h3>Skjald is connected to Microsoft Calendar.</h3><p>You can close this window.</p></body></html>";
const FAILURE_HTML: &str = "<html><body><h3>Microsoft Calendar connection failed.</h3><p>You can close this window and try again in Skjald.</p></body></html>";

/// Binds a one-shot loopback HTTP listener on an OS-assigned port with a
/// single root (`/`) route, mirroring `local_api::server::spawn`'s
/// bind-before-return pattern. The route lives at `/` rather than Google's
/// `/callback` because Entra's loopback redirect-URI matching (RFC 8252
/// §7.3/8.3) only special-cases the *port* for a registered bare
/// `http://localhost` value, not the path -- so the redirect URI sent to
/// Microsoft must be the bare `http://localhost:<port>` root. Serves exactly
/// one request (Microsoft's OAuth redirect), validates `state` for CSRF,
/// then shuts itself down.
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
        "/",
        get(move |Query(params): Query<CallbackQuery>| {
            let result_tx = result_tx.clone();
            let cancel = cancel_for_handler.clone();
            let expected_state = expected_state.clone();
            async move {
                let outcome = if let Some(err) = params.error {
                    Err(format!("Microsoft returned an error: {}", err))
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
            log::error!("Microsoft Calendar OAuth loopback listener error: {}", e);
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
            Err(
                "Timed out waiting for Microsoft sign-in -- the browser tab may have been closed"
                    .to_string(),
            )
        }
    }
}

/// Redeems the authorization code for tokens. Deliberately sends no `client_secret`: Entra's
/// "Mobile and desktop applications" platform is a public client (see the core module).
pub async fn exchange_code_for_tokens(
    client_id: &str,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, String> {
    skjald_core::calendar::microsoft::exchange_code_for_tokens(
        &Endpoints::default(),
        client_id,
        code,
        code_verifier,
        redirect_uri,
    )
    .await
}

pub async fn refresh_access_token(
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, String> {
    skjald_core::calendar::microsoft::refresh_access_token(&Endpoints::default(), client_id, refresh_token).await
}

/// Entra's "Mobile and desktop applications" platform accepts any app-chosen custom URL
/// scheme as a redirect URI (unlike Google, which requires a distinct client type), so the
/// *value* of the desktop app's existing SKJALD_MICROSOFT_CLIENT_ID can be reused on iOS --
/// it just needs to be added as an extra redirect URI on the existing Azure app
/// registration. The *delivery mechanism* still has to change, though, and the value is
/// deployment-specific (this codebase is multi-tenant) so it can't be a plain constant
/// either -- see `ios_client_id` in oauth.rs (the Google equivalent) for the full
/// explanation; this mirrors it exactly, just reusing the same env var name desktop uses
/// since the value itself can be identical between the two platforms.
#[cfg(target_os = "ios")]
pub fn ios_client_id() -> Result<String, String> {
    option_env!("SKJALD_MICROSOFT_CLIENT_ID")
        .map(str::to_string)
        .ok_or_else(|| {
            // The detail is for whoever built the app; the person gets the plain line.
            log::warn!(
                "Microsoft Calendar: SKJALD_MICROSOFT_CLIENT_ID is not set \
                 (frontend/src-tauri/ios-secrets.env)"
            );
            "Microsoft Outlook Calendar isn't available in this version of Skjald.".to_string()
        })
}

/// Must match the CFBundleURLTypes entry in frontend/src-tauri/Info.plist. Not
/// tenant-specific (Microsoft doesn't dictate this the way Google does), so a plain constant
/// is fine here.
#[cfg(target_os = "ios")]
pub const IOS_CALLBACK_SCHEME: &str = "skjald";

/// Parses `code`/`state`/`error` out of an OAuth redirect URL and validates the CSRF
/// `state`, mirroring `spawn_callback_listener`'s `CallbackQuery` handling above -- used by
/// the iOS ASWebAuthenticationSession path, which gets the full redirect URL back directly
/// from the plugin instead of receiving it as an HTTP request on a loopback listener.
#[cfg(target_os = "ios")]
pub fn extract_oauth_code(callback_url: &str, expected_state: &str) -> Result<String, String> {
    let url = url::Url::parse(callback_url)
        .map_err(|e| format!("Failed to parse Microsoft OAuth callback URL: {}", e))?;
    let params: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        return Err(format!("Microsoft returned an error: {}", err));
    }
    if params.get("state").map(String::as_str) != Some(expected_state) {
        return Err("OAuth state mismatch -- possible CSRF, please try again".to_string());
    }
    params
        .get("code")
        .cloned()
        .ok_or_else(|| "Callback missing an authorization code".to_string())
}

// Deliberately no `revoke_token`: Microsoft's v2.0 endpoint has no public
// per-refresh-token revoke REST call for public clients. Disconnect
// (`api_disconnect_microsoft_calendar`) is local-DB-delete only -- a
// documented limitation, not an oversight.

/// The connected account's own email (Graph `/me`).
pub async fn fetch_account_email(access_token: &str) -> Result<String, String> {
    skjald_core::calendar::microsoft::fetch_account_email(&Endpoints::default(), access_token).await
}
