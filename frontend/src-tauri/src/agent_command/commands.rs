// Tauri commands for the experimental Agent Command HUD button. Mirrors
// `dictation::commands`'s hotkey-guard shape (own independent session/guard
// statics - concurrent use of both HUD buttons is an accepted undefined
// behavior per the plan's Non-Goals) and `local_api::commands`'s
// state-to-repository plumbing.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use log::{error, info};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

use crate::database::models::AgentCommandSettings;
use crate::database::repositories::agent_command_settings::AgentCommandSettingsRepository;
use crate::database::repositories::setting::SettingsRepository;
use crate::dictation::DictationSession;
use crate::state::AppState;

use super::{client, popover};

static AGENT_SESSION: Mutex<Option<DictationSession>> = Mutex::new(None);

/// Closes the same TOCTOU window `dictation::commands::STARTING_SESSION`
/// guards against for double-press hotkeys - here, a double-click of the HUD
/// button before the first click's session has finished starting.
static STARTING_SESSION: AtomicBool = AtomicBool::new(false);

fn default_settings() -> AgentCommandSettings {
    AgentCommandSettings {
        id: "1".to_string(),
        enabled: false,
        vision_model: None,
    }
}

fn emit_agent_hud_state<R: Runtime>(app: &AppHandle<R>, state: &str) {
    if let Some(window) = app.get_webview_window(crate::dictation::hud::HUD_LABEL) {
        let _ = window.emit("agent-command-hud-state", state);
    }
}

#[derive(Serialize)]
pub struct AgentCommandConfig {
    pub enabled: bool,
    #[serde(rename = "visionModel")]
    pub vision_model: Option<String>,
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
}

#[tauri::command]
pub async fn get_agent_command_config(
    state: State<'_, AppState>,
) -> Result<AgentCommandConfig, String> {
    let pool = state.db_manager.pool();

    let settings = AgentCommandSettingsRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load agent command settings: {}", e))?
        .unwrap_or_else(default_settings);

    // Reuses the shared `settings.ollamaEndpoint` column rather than
    // duplicating it in `agent_command_settings` - one Ollama endpoint app-wide.
    let ollama_endpoint = SettingsRepository::get_model_config(pool)
        .await
        .map_err(|e| format!("Failed to load ollama endpoint: {}", e))?
        .and_then(|s| s.ollama_endpoint);

    Ok(AgentCommandConfig {
        enabled: settings.enabled,
        vision_model: settings.vision_model,
        ollama_endpoint,
    })
}

#[tauri::command]
pub async fn save_agent_command_config<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    enabled: bool,
    vision_model: Option<String>,
) -> Result<(), String> {
    let pool = state.db_manager.pool();

    AgentCommandSettingsRepository::set_enabled(pool, enabled)
        .await
        .map_err(|e| format!("Failed to save agent command enabled flag: {}", e))?;

    if let Some(model) = &vision_model {
        AgentCommandSettingsRepository::set_vision_model(pool, model)
            .await
            .map_err(|e| format!("Failed to save agent command vision model: {}", e))?;
    }

    // The HUD window is created once at startup and never remounts, so it can't
    // re-fetch config on its own - push the live value the same way
    // `dictation-quick-select-languages-changed` does for dictation preferences.
    let _ = app.emit("agent-command-enabled-changed", enabled);

    Ok(())
}

async fn load_active_config(pool: &SqlitePool) -> Result<(String, String), String> {
    let settings = AgentCommandSettingsRepository::get(pool)
        .await
        .map_err(|e| format!("Failed to load agent command settings: {}", e))?
        .unwrap_or_else(default_settings);

    let vision_model = settings
        .vision_model
        .ok_or_else(|| "No vision model configured - set one in Settings > Beta".to_string())?;

    let ollama_endpoint = SettingsRepository::get_model_config(pool)
        .await
        .map_err(|e| format!("Failed to load ollama endpoint: {}", e))?
        .and_then(|s| s.ollama_endpoint)
        .unwrap_or_else(|| "http://localhost:11434".to_string());

    Ok((ollama_endpoint, vision_model))
}

/// Press-and-hold started: begin capturing the spoken command. Mirrors
/// `dictation::commands::on_hotkey_pressed` but triggered by a HUD click.
#[tauri::command]
pub async fn start_agent_command_from_hud<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    if AGENT_SESSION.lock().unwrap().is_some() {
        return Ok(());
    }
    if STARTING_SESSION.swap(true, Ordering::SeqCst) {
        return Ok(());
    }

    let result = DictationSession::start(&app).await;
    STARTING_SESSION.store(false, Ordering::SeqCst);

    match result {
        Ok(session) => {
            *AGENT_SESSION.lock().unwrap() = Some(session);
            emit_agent_hud_state(&app, "listening");
            Ok(())
        }
        Err(e) => {
            error!("Agent Command: failed to start session: {}", e);
            Err(e.to_string())
        }
    }
}

/// Press-and-hold released: stop capture, transcribe, propose an action plan
/// via the local vision model, and show the popover pre-filled with it.
#[tauri::command]
pub async fn stop_agent_command_from_hud<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let Some(session) = AGENT_SESSION.lock().unwrap().take() else {
        return Ok(());
    };

    emit_agent_hud_state(&app, "transcribing");

    let transcript = match session.stop(&app).await {
        Ok(text) => text,
        Err(e) => {
            error!("Agent Command: transcription failed: {}", e);
            emit_agent_hud_state(&app, "idle");
            return Err(e.to_string());
        }
    };

    if transcript.is_empty() {
        info!("Agent Command: no speech detected");
        emit_agent_hud_state(&app, "idle");
        return Ok(());
    }

    let pool = state.db_manager.pool();
    let (ollama_endpoint, vision_model) = match load_active_config(pool).await {
        Ok(cfg) => cfg,
        Err(e) => {
            emit_agent_hud_state(&app, "idle");
            return Err(e);
        }
    };

    emit_agent_hud_state(&app, "proposing");

    match client::propose_actions(&ollama_endpoint, &vision_model, &transcript).await {
        Ok(plan) => {
            popover::show_with_proposal(&app, &plan);
            emit_agent_hud_state(&app, "idle");
            Ok(())
        }
        Err(e) => {
            error!("Agent Command: propose failed: {}", e);
            emit_agent_hud_state(&app, "idle");
            Err(e.to_string())
        }
    }
}

/// Popover "Accept": run the (possibly user-edited) plan against the live
/// desktop. Progress streams via `agent-command-progress`/`-done`/`-error`
/// events (see `client::execute_plan`).
#[tauri::command]
pub async fn submit_agent_action_plan<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, AppState>,
    plan: String,
) -> Result<(), String> {
    let pool = state.db_manager.pool();
    let (ollama_endpoint, vision_model) = load_active_config(pool).await?;

    popover::hide(&app);

    client::execute_plan(&app, &ollama_endpoint, &vision_model, &plan)
        .await
        .map_err(|e| e.to_string())
}

/// Popover "Cancel": dismiss without executing anything.
#[tauri::command]
pub async fn cancel_agent_action_plan<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    popover::hide(&app);
    Ok(())
}
