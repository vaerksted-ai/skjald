use crate::database::repositories::device_cert::DeviceCertRepository;
use crate::identity::{self, keypair};
use crate::state::AppState;
use crate::sync::client::SyncClient;
use crate::sync::{device_display_name, refresh_token};
use chrono::{DateTime, Utc};
use serde::Serialize;
use tauri::State;

/// Response shape for both `enable_sync` and `get_sync_status`: whatever the
/// frontend needs to reflect current sync state, and nothing security
/// sensitive (no session token -- never persisted in the first place; no
/// signature/cert bytes beyond what's needed to display status).
#[derive(Debug, Clone, Serialize)]
pub struct SyncStatus {
    pub enabled: bool,
    pub device_id: Option<String>,
    pub identity_id: Option<String>,
    pub email: Option<String>,
    pub expires_at: Option<String>,
}

impl SyncStatus {
    fn disabled() -> Self {
        SyncStatus {
            enabled: false,
            device_id: None,
            identity_id: None,
            email: None,
            expires_at: None,
        }
    }
}

/// Design doc §6 steps 2-3, driven end-to-end from a completed Supabase
/// magic-link/OAuth sign-in (see `frontend/src/lib/vaerksted-auth.ts`):
///
/// 1. Load (or generate, on a device that somehow reached this command
///    before ever calling `get_device_identity`) this device's Ed25519
///    keypair -- reuses `identity::keypair::load_or_generate_signing_key`
///    directly, the same function `identity::commands::get_device_identity`
///    calls, so the keygen logic itself is never duplicated.
/// 2. `POST /identities` with the Supabase access token -> vaerksted-auth
///    session token (idempotent upsert -- works whether this Supabase user
///    already has a vaerksted identity or not).
/// 3. `POST /devices` with that session token -> the signed device cert.
///    Store it verbatim in the local `device_cert` table.
/// 4. Store the Supabase **refresh token** in the OS keychain (distinct
///    entry from M1's device key) so the background renewal worker can
///    silently mint fresh certs later -- see `sync::renewal`.
/// 5. Discard the vaerksted-auth session token -- it is a local variable
///    that simply goes out of scope at the end of this function. It is
///    never written to SQLite, the keychain, or a log line.
///
/// Per the design doc's hard invariant (§6: "an expired or missing device
/// cert never restricts local-only functionality"), a failure anywhere in
/// this command only prevents *sync* from becoming available -- it must
/// never be wired into any local recording/transcription/storage command's
/// preconditions.
#[tauri::command]
pub async fn enable_sync(
    state: State<'_, AppState>,
    supabase_access_token: String,
    supabase_refresh_token: String,
) -> Result<SyncStatus, String> {
    let pool = state.db_manager.pool();

    let signing_key = keypair::load_or_generate_signing_key()
        .map_err(|e| format!("Failed to load or generate device identity key: {}", e))?;
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let platform = identity::current_platform();
    let display_name = device_display_name();

    let client = SyncClient::new();

    let identity_response = client
        .create_or_login_identity(&supabase_access_token)
        .await
        .map_err(|e| format!("Failed to create/login vaerksted identity: {}", e))?;

    let cert = client
        .register_device(
            &identity_response.session_token,
            &public_key_hex,
            platform,
            Some(&display_name),
        )
        .await
        .map_err(|e| format!("Failed to register device with vaerksted-auth: {}", e))?;
    // `identity_response.session_token` is not referenced again below and is
    // dropped at the end of this function -- see point 5 in the doc comment
    // above. It is deliberately never passed to a repository or logger.

    DeviceCertRepository::upsert(
        pool,
        &cert.device_id,
        &cert.identity_id,
        &cert.public_key,
        &cert.expires_at,
        &cert.signature,
    )
    .await
    .map_err(|e| format!("Failed to store device cert locally: {}", e))?;

    // Best-effort: a keychain write failure here shouldn't undo the cert we
    // already have (the invariant only requires that missing sync state
    // never gates local features -- it doesn't require enable_sync itself to
    // be all-or-nothing). It does mean the renewal worker won't be able to
    // renew silently later, so this is logged loudly.
    if let Err(e) = refresh_token::store_refresh_token(&supabase_refresh_token) {
        log::warn!(
            "Enabled sync, but failed to store Supabase refresh token for silent renewal: {}",
            e
        );
    }

    log::info!(
        "Sync enabled: device {} registered under identity {}",
        cert.device_id,
        cert.identity_id
    );

    Ok(SyncStatus {
        enabled: true,
        device_id: Some(cert.device_id),
        identity_id: Some(cert.identity_id),
        email: identity_response.email,
        expires_at: Some(cert.expires_at),
    })
}

/// Whether this device currently has a valid (non-expired) local device
/// cert, for the frontend to reflect current sync state. **Read-only, makes
/// no network call, and -- like `identity::commands::get_device_identity` --
/// must never be used anywhere as a gate on local functionality.** A missing
/// or expired cert here means only "sync is unavailable until the user
/// re-enables it or the renewal worker succeeds," never "some local feature
/// should be disabled."
#[tauri::command]
pub async fn get_sync_status(state: State<'_, AppState>) -> Result<SyncStatus, String> {
    let pool = state.db_manager.pool();

    let cert = DeviceCertRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load device cert: {}", e))?;

    let Some(cert) = cert else {
        return Ok(SyncStatus::disabled());
    };

    let expired = DateTime::parse_from_rfc3339(&cert.expires_at)
        .map(|expires_at| expires_at.with_timezone(&Utc) <= Utc::now())
        // An unparseable expires_at is treated as expired rather than
        // panicking or silently reporting a valid cert -- conservative
        // failure mode for a status check that only gates sync, not local
        // functionality.
        .unwrap_or(true);

    Ok(SyncStatus {
        enabled: !expired,
        device_id: Some(cert.device_id),
        identity_id: Some(cert.identity_id),
        email: None,
        expires_at: Some(cert.expires_at),
    })
}
