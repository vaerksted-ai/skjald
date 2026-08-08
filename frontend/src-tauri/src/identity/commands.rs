use crate::database::models::DeviceIdentity as DeviceIdentityModel;
use crate::database::repositories::identity::IdentityRepository;
use crate::identity::keypair;
use crate::state::AppState;
use chrono::Utc;
use serde::Serialize;
use tauri::State;
use uuid::Uuid;

/// Response shape for `get_device_identity`. Deliberately narrower than the
/// DB row (`DeviceIdentityModel`): no `created_at`, and -- as always -- never
/// the private key, which never leaves the OS keychain in the first place.
#[derive(Serialize)]
pub struct DeviceIdentity {
    pub device_id: String,
    pub public_key: String,
    pub platform: String,
}

impl From<DeviceIdentityModel> for DeviceIdentity {
    fn from(model: DeviceIdentityModel) -> Self {
        DeviceIdentity {
            device_id: model.device_id,
            public_key: model.public_key,
            platform: model.platform,
        }
    }
}

/// Returns this device's local identity (device id + Ed25519 public key +
/// platform), generating the keypair and its `device_identity` row on first
/// call. Idempotent -- safe to call repeatedly.
///
/// Purely local infrastructure (vaerksted-auth-and-sync M1, design doc §6
/// step 1 / §7 `LocalOnly` state): **makes no network calls whatsoever**.
/// This is the only Tauri command that reads or writes `device_identity`,
/// and per the design doc's hard invariant (§6: "an expired or missing
/// device cert never restricts local-only functionality"), no other command
/// anywhere in this codebase should ever branch on whether this table has a
/// row -- this command is purely additive.
#[tauri::command]
pub async fn get_device_identity(state: State<'_, AppState>) -> Result<DeviceIdentity, String> {
    let pool = state.db_manager.pool();

    if let Some(existing) = IdentityRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load device identity: {}", e))?
    {
        return Ok(existing.into());
    }

    // No row yet. This is either a genuine first run, or the local DB was
    // recreated while the OS keychain entry survived (e.g. a reinstall that
    // preserved Keychain data) -- `load_or_generate_signing_key` handles
    // both cases by reusing an existing keychain key rather than minting a
    // second one, so the device's cryptographic identity never rotates
    // silently underneath a fresh `device_id`.
    let signing_key = keypair::load_or_generate_signing_key()
        .map_err(|e| format!("Failed to load or generate device identity key: {}", e))?;
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());

    let device_id = format!("device-{}", Uuid::new_v4());
    let platform = crate::identity::current_platform();
    let created_at = Utc::now();

    IdentityRepository::create(pool, &device_id, &public_key_hex, platform, created_at)
        .await
        .map_err(|e| format!("Failed to persist device identity: {}", e))?;

    log::info!("Generated new device identity {}", device_id);

    Ok(DeviceIdentity {
        device_id,
        public_key: public_key_hex,
        platform: platform.to_string(),
    })
}
