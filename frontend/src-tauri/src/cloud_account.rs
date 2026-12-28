//! The Skjald Cloud account (sign-in, status, entitlement, delete): `skjald_core::cloud::account`.
//! This file keeps the Tauri commands and, on iOS, the native Sign in with Apple sheet.

use tauri::{AppHandle, Runtime, State};

use crate::state::AppState;

pub use skjald_core::cloud::account::*;

// --- Commands -------------------------------------------------------------------------

/// Developer panel: where the app talks to. See `set_service_url`.
#[tauri::command]
pub async fn api_set_cloud_service_url(state: State<'_, AppState>, url: String) -> Result<CloudStatus, String> {
    let pool = state.db_manager.pool();
    set_service_url(pool, &url).await?;
    Ok(status(pool).await)
}

#[tauri::command]
pub async fn api_cloud_status(state: State<'_, AppState>) -> Result<CloudStatus, String> {
    Ok(status(state.db_manager.pool()).await)
}

/// iPhone and iPad: the native Sign in with Apple sheet, then the service.
#[tauri::command]
pub async fn api_cloud_sign_in_apple(state: State<'_, AppState>) -> Result<CloudStatus, String> {
    #[cfg(target_os = "ios")]
    {
        let credential = tokio::task::spawn_blocking(crate::cloud_apple_ios::sign_in).await.map_err(|e| e.to_string())??;
        sign_in_apple(state.db_manager.pool(), &credential.identity_token, &credential.raw_nonce, credential.authorization_code.as_deref()).await.map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = state;
        Err(APPLE_SIGN_IN_UNAVAILABLE.to_string())
    }
}

/// Sign in with Google (every platform): the OAuth flow of the calendar connection (a loopback listener on desktop, the
/// in-app web sheet on iOS) asking for identity only, then the ID token goes to the service, which checks it and
/// answers with a session. Backing out of the browser is a "cancel", like Apple's sheet. Needs the same Google
/// client as the calendar (`SKJALD_GOOGLE_CLIENT_ID`); the service must list that client in `GOOGLE_CLIENT_IDS`.
#[tauri::command]
pub async fn api_cloud_sign_in_google<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    oauth_state: State<'_, crate::calendar::state::CalendarOAuthState>,
) -> Result<CloudStatus, String> {
    let _guard = oauth_state.try_lock_sign_in()?;
    let (id_token, nonce, refresh_token) = google_id_token(&app).await.map_err(|e| {
        log::warn!("Google sign-in failed: {e}");
        e
    })?;
    let status = sign_in_google(state.db_manager.pool(), &id_token, &nonce).await.map_err(|e| e.to_string())?;
    // Kept on this device only, for "Delete account" to revoke. Never sent to the service.
    remember_google_refresh_token(state.db_manager.pool(), refresh_token.as_deref()).await;
    Ok(status)
}

const GOOGLE_SIGN_IN_UNAVAILABLE: &str = "Sign in with Google isn't available in this version of Skjald.";
const SIGN_IN_SUCCESS_HTML: &str = "<html><body><h3>You are signed in to Skjald.</h3><p>You can close this window.</p></body></html>";
const SIGN_IN_FAILURE_HTML: &str = "<html><body><h3>Google sign-in failed.</h3><p>You can close this window and try again in Skjald.</p></body></html>";

/// Runs Authorization Code + PKCE with `openid email` and returns Google's ID token with the nonce it carries, and the
/// refresh token Google sent (kept on the device so deleting the account can revoke it).
async fn google_id_token<R: Runtime>(app: &AppHandle<R>) -> Result<(String, String, Option<String>), String> {
    use crate::calendar::oauth::{exchange_code_for_tokens, generate_csrf_state, generate_pkce_pair};
    use skjald_core::calendar::{google::build_sign_in_url, Endpoints};

    let pkce = generate_pkce_pair();
    let csrf_state = generate_csrf_state();
    let nonce = generate_csrf_state() + &generate_csrf_state(); // 44 characters: the service wants at least 8

    #[cfg(target_os = "ios")]
    let (client_id, code, redirect_uri) = {
        use crate::calendar::oauth::{extract_oauth_code, ios_callback_scheme, ios_client_id};
        let client_id = ios_client_id().map_err(|_| GOOGLE_SIGN_IN_UNAVAILABLE.to_string())?;
        let callback_scheme = ios_callback_scheme(&client_id);
        let redirect_uri = format!("{callback_scheme}:/oauth2redirect");
        let auth_url = build_sign_in_url(&Endpoints::default(), &client_id, &redirect_uri, &pkce.challenge, &csrf_state, &nonce)?;
        let app_for_auth = app.clone();
        let callback_url = tauri::async_runtime::spawn_blocking(move || {
            tauri_plugin_web_auth::WebAuthExt::web_auth(&app_for_auth).authenticate(auth_url, callback_scheme)
        })
        .await
        .map_err(|e| format!("Google sign-in task panicked: {e}"))?
        .map_err(|e| format!("Google sign-in failed: {e}"))?;
        let code = extract_oauth_code(&callback_url, &csrf_state)?;
        (client_id, code, redirect_uri)
    };

    #[cfg(not(target_os = "ios"))]
    let (client_id, code, redirect_uri) = {
        use crate::calendar::oauth::{spawn_callback_listener_with_pages, wait_for_callback};
        let client_id = crate::calendar::credentials::google_client_id().ok_or_else(|| {
            log::warn!("Google sign-in: SKJALD_GOOGLE_CLIENT_ID is not set");
            GOOGLE_SIGN_IN_UNAVAILABLE.to_string()
        })?;
        let (port, callback_rx, listener_handle) =
            spawn_callback_listener_with_pages(csrf_state.clone(), SIGN_IN_SUCCESS_HTML, SIGN_IN_FAILURE_HTML)
                .await
                .map_err(|e| format!("Failed to start local OAuth listener: {e}"))?;
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let auth_url = build_sign_in_url(&Endpoints::default(), &client_id, &redirect_uri, &pkce.challenge, &csrf_state, &nonce)?;
        crate::api::open_external_url(app.clone(), auth_url)
            .await
            .map_err(|e| format!("Failed to open browser for Google sign-in: {e}"))?;
        let code = wait_for_callback(callback_rx, listener_handle).await?;
        (client_id, code, redirect_uri)
    };

    #[cfg(target_os = "ios")]
    let client_secret: Option<String> = None;
    #[cfg(not(target_os = "ios"))]
    let client_secret: Option<String> = Some(crate::calendar::credentials::google_client_secret().ok_or_else(|| {
        log::warn!("Google sign-in: SKJALD_GOOGLE_CLIENT_SECRET is not set");
        GOOGLE_SIGN_IN_UNAVAILABLE.to_string()
    })?);

    let tokens = exchange_code_for_tokens(&client_id, client_secret.as_deref(), &code, &pkce.verifier, &redirect_uri).await?;
    let id_token = tokens.id_token.ok_or_else(|| "Google did not return an ID token. Please try again.".to_string())?;
    Ok((id_token, nonce, tokens.refresh_token))
}

#[tauri::command]
pub async fn api_cloud_email_start(state: State<'_, AppState>, email: String) -> Result<(), String> {
    email_start(state.db_manager.pool(), &email).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn api_cloud_email_verify(state: State<'_, AppState>, email: String, code: String) -> Result<CloudStatus, String> {
    email_verify(state.db_manager.pool(), &email, &code).await.map_err(|e| e.to_string())
}

/// Developer panel: sign in as `email` against a service started with `DEV_LOGIN=1`.
#[tauri::command]
pub async fn api_cloud_dev_sign_in(state: State<'_, AppState>, email: String) -> Result<CloudStatus, String> {
    dev_sign_in(state.db_manager.pool(), &email).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn api_cloud_sign_out(state: State<'_, AppState>) -> Result<(), String> {
    sign_out(state.db_manager.pool()).await;
    Ok(())
}

#[tauri::command]
pub async fn api_cloud_delete_account(state: State<'_, AppState>) -> Result<DeleteAccountResult, String> {
    Ok(delete_account(state.db_manager.pool()).await)
}

#[tauri::command]
pub async fn api_cloud_register_entitlement(state: State<'_, AppState>, signed_transaction: String) -> Result<EntitlementResult, String> {
    if signed_transaction.trim().is_empty() {
        return Err("There is no purchase to register.".to_string());
    }
    register_entitlement(state.db_manager.pool(), signed_transaction.trim()).await.map_err(|e| e.to_string())
}


/// Starts buying a plan by card (Mac, Windows, Linux; the iPhone uses the App Store): asks the service for a Stripe Checkout
/// page and opens it in the browser. The app then notices the plan by asking `api_cloud_status` again.
#[tauri::command]
pub async fn api_cloud_checkout<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, tier: String) -> Result<(), String> {
    if tier != "cloud39" && tier != "cloud79" {
        return Err("Choose Cloud 39 or Cloud 79.".to_string());
    }
    let url = checkout_url(state.db_manager.pool(), &tier).await.map_err(|e| e.to_string())?;
    crate::api::open_external_url(app, url).await
}

/// The card prices for the plan list (public on the service, so it works signed out).
#[tauri::command]
pub async fn api_cloud_prices(state: State<'_, AppState>) -> Result<Vec<CardPrice>, String> {
    card_prices(state.db_manager.pool()).await.map_err(|e| e.to_string())
}

/// Opens Stripe's page for managing the card subscription (cancel, change card, invoices) in the browser.
#[tauri::command]
pub async fn api_cloud_portal<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>) -> Result<(), String> {
    let url = portal_url(state.db_manager.pool()).await.map_err(|e| e.to_string())?;
    crate::api::open_external_url(app, url).await
}
