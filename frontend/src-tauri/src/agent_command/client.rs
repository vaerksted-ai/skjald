// High-level client API for the agent-command sidecar: propose a plain-text
// action plan from a transcript + screenshot, and execute a (possibly
// user-edited) plan, streaming progress back as Tauri events. Adapted from
// `summary::summary_engine::client`'s lazy global manager + shutdown shape.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use tauri::{AppHandle, Emitter, Runtime};
use tokio::sync::Mutex;

use super::sidecar::AgentSidecarManager;

/// Generous on purpose: the Phase 0 spike measured a single local vision call
/// taking several minutes under GPU VRAM contention. Applies both to the
/// single-response `propose` call and to the wait for *each* line of a
/// streaming `execute` call (see `AgentSidecarManager::send_streaming_request`).
const REQUEST_TIMEOUT_SECS: u64 = 900;

lazy_static::lazy_static! {
    static ref SIDECAR_MANAGER: Arc<Mutex<Option<Arc<AgentSidecarManager>>>> = Arc::new(Mutex::new(None));
}

async fn get_or_init_manager() -> Arc<AgentSidecarManager> {
    let mut global = SIDECAR_MANAGER.lock().await;
    if global.is_none() {
        *global = Some(Arc::new(AgentSidecarManager::new()));
    }
    global.clone().unwrap()
}

/// Screenshots the desktop (sidecar-side) and asks the local vision model to
/// turn `transcript` into a numbered plain-text action list.
pub async fn propose_actions(ollama_endpoint: &str, vision_model: &str, transcript: &str) -> Result<String> {
    let manager = get_or_init_manager().await;
    manager.ensure_running(ollama_endpoint, vision_model).await?;

    let request = serde_json::json!({"type": "propose", "transcript": transcript}).to_string();
    let response_json = manager
        .send_request(request, Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .await?;

    let response: serde_json::Value = serde_json::from_str(&response_json)
        .map_err(|e| anyhow!("Failed to parse propose response: {} ({})", e, response_json))?;

    match response.get("type").and_then(|t| t.as_str()) {
        Some("proposal") => response
            .get("text")
            .and_then(|t| t.as_str())
            .map(|s| s.to_string())
            .ok_or_else(|| anyhow!("proposal response missing text")),
        Some("error") => Err(anyhow!(response
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown sidecar error")
            .to_string())),
        _ => Err(anyhow!("Unexpected propose response: {}", response_json)),
    }
}

/// Runs the Cua agent loop against `plan`, emitting `agent-command-progress`
/// for each step and a terminal `agent-command-done`/`agent-command-error`.
/// Returns `Err` if the plan ended in an error (in addition to the emitted
/// event), so callers don't have to duplicate error handling per-event.
pub async fn execute_plan<R: Runtime>(
    app: &AppHandle<R>,
    ollama_endpoint: &str,
    vision_model: &str,
    plan: &str,
) -> Result<()> {
    let manager = get_or_init_manager().await;
    manager.ensure_running(ollama_endpoint, vision_model).await?;

    let request = serde_json::json!({"type": "execute", "plan": plan}).to_string();
    let mut terminal_error: Option<String> = None;

    manager
        .send_streaming_request(request, Duration::from_secs(REQUEST_TIMEOUT_SECS), |line| {
            match line.get("type").and_then(|t| t.as_str()) {
                Some("progress") => {
                    let data = line.get("data").cloned().unwrap_or(serde_json::Value::Null);
                    let _ = app.emit("agent-command-progress", data);
                }
                Some("done") => {
                    let _ = app.emit("agent-command-done", ());
                }
                Some("error") => {
                    let message = line
                        .get("message")
                        .and_then(|m| m.as_str())
                        .unwrap_or("unknown sidecar error")
                        .to_string();
                    let _ = app.emit("agent-command-error", message.clone());
                    terminal_error = Some(message);
                }
                _ => {}
            }
        })
        .await?;

    match terminal_error {
        Some(message) => Err(anyhow!(message)),
        None => Ok(()),
    }
}

/// Detaches the current manager and drains active requests in the background.
pub async fn shutdown_sidecar_gracefully() -> Result<()> {
    let manager_opt = {
        let mut global = SIDECAR_MANAGER.lock().await;
        global.take()
    };

    if let Some(manager) = manager_opt {
        tokio::spawn(async move {
            if let Err(e) = manager.shutdown_gracefully().await {
                log::error!("Agent Command: error during graceful shutdown: {}", e);
            }
        });
    }

    Ok(())
}

/// Force shutdown for app exit - blocks until the sidecar process is terminated.
pub async fn force_shutdown_sidecar() -> Result<()> {
    let manager_opt = {
        let mut global = SIDECAR_MANAGER.lock().await;
        global.take()
    };

    if let Some(manager) = manager_opt {
        log::info!("Agent Command: force shutting down sidecar for app exit");
        manager.shutdown().await?;
    }

    Ok(())
}
