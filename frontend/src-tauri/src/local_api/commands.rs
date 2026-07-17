use crate::database::models::LocalApiSettings;
use crate::database::repositories::local_api_settings::LocalApiSettingsRepository;
use crate::local_api::key::{generate_api_key, hash_api_key};
use crate::local_api::state::LocalApiRuntimeState;
use crate::state::AppState;
use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime, State};

fn default_settings() -> LocalApiSettings {
    LocalApiSettings {
        id: "1".to_string(),
        enabled: false,
        port: 4757,
        hashed_api_key: None,
        key_created_at: None,
    }
}

#[derive(Serialize)]
pub struct LocalApiStatus {
    pub enabled: bool,
    pub running: bool,
    pub port: i64,
    pub has_api_key: bool,
    pub key_created_at: Option<chrono::DateTime<chrono::Utc>>,
}

#[tauri::command]
pub async fn api_get_local_api_status(
    state: State<'_, AppState>,
    runtime: State<'_, LocalApiRuntimeState>,
) -> Result<LocalApiStatus, String> {
    let pool = state.db_manager.pool();
    let settings = LocalApiSettingsRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load local API settings: {}", e))?
        .unwrap_or_else(default_settings);

    let running_port = runtime.running_port().await;

    Ok(LocalApiStatus {
        enabled: settings.enabled,
        running: running_port.is_some(),
        port: running_port.map(|p| p as i64).unwrap_or(settings.port),
        has_api_key: settings.hashed_api_key.is_some(),
        key_created_at: settings.key_created_at,
    })
}

/// Enables the local API and starts the listener. If no API key has ever been
/// generated, one is created now and returned in plaintext exactly once —
/// otherwise `None` (the existing key remains valid).
#[tauri::command]
pub async fn api_enable_local_api(
    state: State<'_, AppState>,
    runtime: State<'_, LocalApiRuntimeState>,
) -> Result<Option<String>, String> {
    let pool = state.db_manager.pool();

    let settings = LocalApiSettingsRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load local API settings: {}", e))?
        .unwrap_or_else(default_settings);

    let new_key = if settings.hashed_api_key.is_none() {
        let key = generate_api_key();
        LocalApiSettingsRepository::set_hashed_key(pool, &hash_api_key(&key))
            .await
            .map_err(|e| format!("Failed to store API key: {}", e))?;
        Some(key)
    } else {
        None
    };

    LocalApiSettingsRepository::set_enabled(pool, true)
        .await
        .map_err(|e| format!("Failed to enable local API: {}", e))?;

    runtime
        .start(pool.clone(), settings.port as u16)
        .await
        .map_err(|e| format!("Local API is enabled but failed to start listening: {}", e))?;

    Ok(new_key)
}

#[tauri::command]
pub async fn api_disable_local_api(
    state: State<'_, AppState>,
    runtime: State<'_, LocalApiRuntimeState>,
) -> Result<(), String> {
    let pool = state.db_manager.pool();

    LocalApiSettingsRepository::set_enabled(pool, false)
        .await
        .map_err(|e| format!("Failed to disable local API: {}", e))?;

    runtime.stop().await;

    Ok(())
}

/// Updates the configured port. If the server is currently enabled, it is
/// restarted on the new port immediately.
#[tauri::command]
pub async fn api_set_local_api_port(
    state: State<'_, AppState>,
    runtime: State<'_, LocalApiRuntimeState>,
    port: i64,
) -> Result<(), String> {
    if !(1024..=65535).contains(&port) {
        return Err("Port must be between 1024 and 65535".to_string());
    }

    let pool = state.db_manager.pool();

    let settings = LocalApiSettingsRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load local API settings: {}", e))?
        .unwrap_or_else(default_settings);

    LocalApiSettingsRepository::set_port(pool, port)
        .await
        .map_err(|e| format!("Failed to set local API port: {}", e))?;

    if settings.enabled {
        runtime
            .start(pool.clone(), port as u16)
            .await
            .map_err(|e| format!("Port updated but failed to restart server: {}", e))?;
    }

    Ok(())
}

/// Returns the new key in plaintext exactly once. Takes effect immediately —
/// `require_api_key` re-reads settings from the database on every request.
#[tauri::command]
pub async fn api_regenerate_local_api_key(state: State<'_, AppState>) -> Result<String, String> {
    let pool = state.db_manager.pool();
    let key = generate_api_key();

    LocalApiSettingsRepository::set_hashed_key(pool, &hash_api_key(&key))
        .await
        .map_err(|e| format!("Failed to store API key: {}", e))?;

    Ok(key)
}

/// Called once at startup (see `lib.rs`) to resume the server if it was left
/// enabled from a previous session. A no-op if the DB isn't managed yet
/// (first launch, before onboarding completes).
pub async fn maybe_autostart<R: Runtime>(app: &AppHandle<R>) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Some(runtime) = app.try_state::<LocalApiRuntimeState>() else {
        return;
    };

    let pool = state.db_manager.pool();
    let settings = match LocalApiSettingsRepository::get(pool).await {
        Ok(Some(settings)) => settings,
        Ok(None) => return,
        Err(e) => {
            log::error!("Failed to load local API settings on startup: {}", e);
            return;
        }
    };

    if settings.enabled {
        if let Err(e) = runtime.start(pool.clone(), settings.port as u16).await {
            log::error!("Failed to autostart local API on startup: {}", e);
        }
    }
}
