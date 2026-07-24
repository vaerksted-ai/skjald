// Sidecar process lifecycle management for the agent-command Python sidecar.
// Adapted from `summary::summary_engine::sidecar::SidecarManager`: same spawn /
// health-check / idle-timeout / shutdown skeleton, but spawns a Python
// interpreter + script (per `agent-sidecar/README.md`) instead of a bundled
// Rust binary, and adds `send_streaming_request` for the multi-line `execute`
// protocol (propose/ping/shutdown are all single request/response, like the
// summary sidecar already handles via `send_request`).

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::{Mutex, RwLock};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

/// Env var pointing at the sidecar, formatted as `<interpreter>;<script.py>` on
/// Windows or `<interpreter>:<script.py>` elsewhere (see `agent-sidecar/README.md`).
const SIDECAR_ENV_VAR: &str = "SKJALD_AGENT_SIDECAR";

/// Shut the sidecar down after this many seconds of inactivity - overridable via
/// `AGENT_SIDECAR_IDLE_TIMEOUT`, mirroring `LLAMA_IDLE_TIMEOUT`.
const DEFAULT_IDLE_TIMEOUT_SECS: u64 = 300;

pub struct AgentSidecarManager {
    child_process: Arc<Mutex<Option<Child>>>,
    stdin_writer: Arc<Mutex<Option<ChildStdin>>>,
    stdout_reader: Arc<Mutex<Option<BufReader<ChildStdout>>>>,
    last_activity: Arc<RwLock<Instant>>,
    is_healthy: Arc<AtomicBool>,
    should_shutdown: Arc<AtomicBool>,
    active_request_count: Arc<AtomicUsize>,

    /// (ollama_endpoint, vision_model) the sidecar is currently running with, if any.
    current_config: Arc<RwLock<Option<(String, String)>>>,

    idle_timeout_secs: u64,
}

/// RAII guard for tracking active requests, decremented on drop.
struct RequestGuard {
    counter: Arc<AtomicUsize>,
}

impl RequestGuard {
    fn new(counter: Arc<AtomicUsize>) -> Self {
        counter.fetch_add(1, Ordering::SeqCst);
        Self { counter }
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

impl AgentSidecarManager {
    pub fn new() -> Self {
        let idle_timeout_secs = std::env::var("AGENT_SIDECAR_IDLE_TIMEOUT")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(DEFAULT_IDLE_TIMEOUT_SECS);

        Self {
            child_process: Arc::new(Mutex::new(None)),
            stdin_writer: Arc::new(Mutex::new(None)),
            stdout_reader: Arc::new(Mutex::new(None)),
            last_activity: Arc::new(RwLock::new(Instant::now())),
            is_healthy: Arc::new(AtomicBool::new(false)),
            should_shutdown: Arc::new(AtomicBool::new(false)),
            active_request_count: Arc::new(AtomicUsize::new(0)),
            current_config: Arc::new(RwLock::new(None)),
            idle_timeout_secs,
        }
    }

    /// Splits `SKJALD_AGENT_SIDECAR` into `(interpreter, script)`. Windows paths
    /// contain `:` (drive letters), so the separator is platform-specific.
    fn resolve_sidecar_command() -> Result<(PathBuf, PathBuf)> {
        let raw = std::env::var(SIDECAR_ENV_VAR).with_context(|| {
            format!(
                "{} is not set - see agent-sidecar/README.md for setup",
                SIDECAR_ENV_VAR
            )
        })?;

        let sep = if cfg!(windows) { ';' } else { ':' };
        let mut parts = raw.splitn(2, sep);
        let interpreter = parts
            .next()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("{} is empty", SIDECAR_ENV_VAR))?;
        let script = parts.next().filter(|s| !s.is_empty()).ok_or_else(|| {
            anyhow!(
                "{} must be formatted as \"<interpreter>{}<script.py>\"",
                SIDECAR_ENV_VAR,
                sep
            )
        })?;

        Ok((PathBuf::from(interpreter), PathBuf::from(script)))
    }

    /// Ensure the sidecar is running with the given config, (re)spawning if the
    /// endpoint or model changed since the last call.
    pub async fn ensure_running(&self, ollama_endpoint: &str, vision_model: &str) -> Result<()> {
        {
            let current = self.current_config.read().await;
            if current.as_ref().map(|(e, m)| (e.as_str(), m.as_str()))
                == Some((ollama_endpoint, vision_model))
                && self.is_healthy()
            {
                self.update_activity().await;
                return Ok(());
            }
        }

        self.spawn(ollama_endpoint, vision_model).await
    }

    async fn spawn(&self, ollama_endpoint: &str, vision_model: &str) -> Result<()> {
        self.shutdown().await?;

        let (interpreter, script) = Self::resolve_sidecar_command()?;
        log::info!(
            "Agent Command: spawning sidecar {} {} --ollama-endpoint {} --vision-model {}",
            interpreter.display(),
            script.display(),
            ollama_endpoint,
            vision_model
        );

        let mut command = tokio::process::Command::new(&interpreter);
        command
            .arg(&script)
            .arg("--ollama-endpoint")
            .arg(ollama_endpoint)
            .arg("--vision-model")
            .arg(vision_model)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());

        #[cfg(target_os = "windows")]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command
            .spawn()
            .with_context(|| format!("Failed to spawn agent-command sidecar via {:?}", interpreter))?;

        let stdin = child.stdin.take().ok_or_else(|| anyhow!("Failed to get stdin"))?;
        let stdout = child.stdout.take().ok_or_else(|| anyhow!("Failed to get stdout"))?;

        {
            let mut child_lock = self.child_process.lock().await;
            *child_lock = Some(child);
        }
        {
            let mut stdin_lock = self.stdin_writer.lock().await;
            *stdin_lock = Some(stdin);
        }
        {
            let mut stdout_lock = self.stdout_reader.lock().await;
            *stdout_lock = Some(BufReader::new(stdout));
        }
        {
            let mut current = self.current_config.write().await;
            *current = Some((ollama_endpoint.to_string(), vision_model.to_string()));
        }

        self.is_healthy.store(true, Ordering::SeqCst);
        self.should_shutdown.store(false, Ordering::SeqCst);
        self.update_activity().await;

        log::info!("Agent Command: sidecar spawned successfully");

        self.start_health_check_loop();
        self.start_idle_check_loop();

        Ok(())
    }

    /// Send a single-line request, wait for a single-line response (used by
    /// `ping`/`propose`).
    pub async fn send_request(&self, request_json: String, timeout: Duration) -> Result<String> {
        let _guard = RequestGuard::new(self.active_request_count.clone());
        self.write_line(&request_json).await?;

        match tokio::time::timeout(timeout, self.read_response()).await {
            Ok(Ok(response)) => {
                self.update_activity().await;
                Ok(response)
            }
            Ok(Err(e)) => Err(e),
            Err(_) => {
                log::error!("Agent Command: request timed out after {:?}, shutting down sidecar", timeout);
                if let Err(shutdown_err) = self.shutdown().await {
                    log::error!("Agent Command: failed to shutdown sidecar after timeout: {}", shutdown_err);
                }
                Err(anyhow!("Request timed out after {:?}", timeout))
            }
        }
    }

    /// Send a single-line request, then read lines (each passed to `on_line`)
    /// until one has `"type":"done"` or `"type":"error"` (used by `execute`).
    /// `per_line_timeout` bounds the wait for *each* line, not the whole call -
    /// a long-running plan is expected to keep emitting progress lines.
    pub async fn send_streaming_request<F>(
        &self,
        request_json: String,
        per_line_timeout: Duration,
        mut on_line: F,
    ) -> Result<()>
    where
        F: FnMut(serde_json::Value),
    {
        let _guard = RequestGuard::new(self.active_request_count.clone());
        self.write_line(&request_json).await?;

        loop {
            let line = match tokio::time::timeout(per_line_timeout, self.read_response()).await {
                Ok(Ok(line)) => line,
                Ok(Err(e)) => return Err(e),
                Err(_) => {
                    log::error!(
                        "Agent Command: streaming request stalled for {:?}, shutting down sidecar",
                        per_line_timeout
                    );
                    if let Err(shutdown_err) = self.shutdown().await {
                        log::error!("Agent Command: failed to shutdown stalled sidecar: {}", shutdown_err);
                    }
                    return Err(anyhow!("Streaming request stalled for {:?}", per_line_timeout));
                }
            };
            self.update_activity().await;

            let value: serde_json::Value = serde_json::from_str(&line)
                .with_context(|| format!("Failed to parse streamed line: {}", line))?;
            let line_type = value.get("type").and_then(|t| t.as_str()).unwrap_or("");
            let is_terminal = line_type == "done" || line_type == "error";
            on_line(value);
            if is_terminal {
                return Ok(());
            }
        }
    }

    async fn write_line(&self, line: &str) -> Result<()> {
        let mut stdin_lock = self.stdin_writer.lock().await;
        let stdin = stdin_lock.as_mut().ok_or_else(|| anyhow!("Sidecar not running"))?;
        stdin.write_all(line.as_bytes()).await.context("Failed to write request to stdin")?;
        stdin.write_all(b"\n").await.context("Failed to write newline")?;
        stdin.flush().await.context("Failed to flush stdin")?;
        Ok(())
    }

    async fn read_response(&self) -> Result<String> {
        let mut stdout_lock = self.stdout_reader.lock().await;
        let reader = stdout_lock.as_mut().ok_or_else(|| anyhow!("Sidecar not running"))?;

        let mut line = String::new();
        reader
            .read_line(&mut line)
            .await
            .context("Failed to read response from stdout")?;

        if line.is_empty() {
            return Err(anyhow!("Sidecar closed stdout (process may have crashed)"));
        }

        Ok(line.trim().to_string())
    }

    async fn send_ping(&self) -> Result<()> {
        let timeout = Duration::from_secs(5);
        self.write_line(&serde_json::json!({"type": "ping"}).to_string()).await?;
        let response = tokio::time::timeout(timeout, self.read_response()).await??;

        let resp: serde_json::Value = serde_json::from_str(&response)?;
        if resp.get("type").and_then(|t| t.as_str()) == Some("pong") {
            Ok(())
        } else {
            Err(anyhow!("Unexpected ping response: {}", response))
        }
    }

    /// Waits for active requests to finish (up to 10 minutes - `execute` plans
    /// can run long), then force-shuts-down.
    pub async fn shutdown_gracefully(&self) -> Result<()> {
        self.should_shutdown.store(true, Ordering::SeqCst);

        let start = Instant::now();
        let max_wait = Duration::from_secs(600);
        loop {
            let count = self.active_request_count.load(Ordering::SeqCst);
            if count == 0 {
                break;
            }
            if start.elapsed() > max_wait {
                log::warn!("Agent Command: timed out waiting for {} active request(s), forcing shutdown", count);
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        self.shutdown().await
    }

    pub async fn shutdown(&self) -> Result<()> {
        self.should_shutdown.store(true, Ordering::SeqCst);

        if self.is_healthy() {
            let request = serde_json::json!({"type": "shutdown"}).to_string();
            let _ = async {
                let mut stdin_lock = self.stdin_writer.lock().await;
                if let Some(stdin) = stdin_lock.as_mut() {
                    stdin.write_all(request.as_bytes()).await?;
                    stdin.write_all(b"\n").await?;
                    stdin.flush().await?;
                }
                Ok::<(), anyhow::Error>(())
            }
            .await;
        }

        {
            let mut child_lock = self.child_process.lock().await;
            if let Some(mut child) = child_lock.take() {
                match tokio::time::timeout(Duration::from_secs(3), child.wait()).await {
                    Ok(Ok(status)) => log::info!("Agent Command: sidecar exited with status: {}", status),
                    Ok(Err(e)) => log::error!("Agent Command: failed to wait for sidecar: {}", e),
                    Err(_) => {
                        log::warn!("Agent Command: sidecar didn't exit gracefully, killing");
                        let _ = child.kill().await;
                    }
                }
            }
        }

        {
            let mut stdin_lock = self.stdin_writer.lock().await;
            *stdin_lock = None;
        }
        {
            let mut stdout_lock = self.stdout_reader.lock().await;
            *stdout_lock = None;
        }
        {
            let mut current = self.current_config.write().await;
            *current = None;
        }

        self.is_healthy.store(false, Ordering::SeqCst);
        log::info!("Agent Command: sidecar shutdown complete");
        Ok(())
    }

    pub fn is_healthy(&self) -> bool {
        self.is_healthy.load(Ordering::SeqCst)
    }

    async fn update_activity(&self) {
        let mut last_activity = self.last_activity.write().await;
        *last_activity = Instant::now();
    }

    async fn seconds_since_activity(&self) -> u64 {
        self.last_activity.read().await.elapsed().as_secs()
    }

    fn clone_handles(&self) -> Self {
        Self {
            child_process: self.child_process.clone(),
            stdin_writer: self.stdin_writer.clone(),
            stdout_reader: self.stdout_reader.clone(),
            last_activity: self.last_activity.clone(),
            is_healthy: self.is_healthy.clone(),
            should_shutdown: self.should_shutdown.clone(),
            active_request_count: self.active_request_count.clone(),
            current_config: self.current_config.clone(),
            idle_timeout_secs: self.idle_timeout_secs,
        }
    }

    fn start_health_check_loop(&self) {
        let manager = self.clone_handles();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(30));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                interval.tick().await;

                if manager.should_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                if !manager.is_healthy() {
                    continue;
                }
                if manager.active_request_count.load(Ordering::SeqCst) > 0 {
                    continue;
                }

                if let Err(e) = manager.send_ping().await {
                    log::warn!("Agent Command: health check failed: {}", e);
                    manager.is_healthy.store(false, Ordering::SeqCst);
                }
            }
        });
    }

    fn start_idle_check_loop(&self) {
        let manager = self.clone_handles();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                interval.tick().await;

                if manager.should_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                if manager.active_request_count.load(Ordering::SeqCst) > 0 {
                    manager.update_activity().await;
                    continue;
                }

                let idle_secs = manager.seconds_since_activity().await;
                if idle_secs > manager.idle_timeout_secs {
                    log::info!(
                        "Agent Command: sidecar idle for {}s (timeout: {}s), shutting down",
                        idle_secs,
                        manager.idle_timeout_secs
                    );
                    if let Err(e) = manager.shutdown().await {
                        log::error!("Agent Command: failed to shutdown idle sidecar: {}", e);
                    }
                    break;
                }
            }
        });
    }
}

impl Drop for AgentSidecarManager {
    fn drop(&mut self) {
        self.should_shutdown.store(true, Ordering::SeqCst);
    }
}
