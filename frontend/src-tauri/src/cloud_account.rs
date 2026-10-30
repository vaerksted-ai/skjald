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
    if tier != "personal" && tier != "business" {
        return Err("Choose Personal or Business.".to_string());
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
