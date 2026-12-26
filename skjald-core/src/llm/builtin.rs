//! The built-in (on-device) model seam.
//!
//! Cloud providers are plain HTTP and live in `client.rs`. The built-in provider runs llama.cpp
//! on the device, and *how* differs by host: the Tauri desktop app starts the `llama-helper`
//! sidecar, the Tauri iOS app and the native SwiftUI app hand a JSON request to a Swift
//! generator in the same process. The core only needs "give me text for this prompt", which is
//! `BuiltinGenerator`; the request and response JSON shared by sidecar and in-process
//! generators are built and parsed here so both hosts speak the same protocol.

use super::builtin_models as models;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

static GENERATING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// True while the on-device outcome model is generating (its weights are in memory).
pub fn is_generating() -> bool {
    GENERATING.load(std::sync::atomic::Ordering::SeqCst) > 0
}

struct GeneratingGuard;
impl GeneratingGuard {
    fn new() -> Self {
        GENERATING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        GeneratingGuard
    }
}
impl Drop for GeneratingGuard {
    fn drop(&mut self) {
        GENERATING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Produces text with the built-in model. Implemented by the host.
pub trait BuiltinGenerator: Send + Sync {
    fn generate<'a>(
        &'a self,
        model_name: &'a str,
        system_prompt: &'a str,
        user_prompt: &'a str,
        cancellation_token: Option<&'a CancellationToken>,
    ) -> BoxFuture<'a, Result<String, String>>;
}

/// What the sidecar protocol's `generate` request carries.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Generate {
        prompt: String,
        max_tokens: Option<i32>,
        context_size: Option<u32>,
        model_path: Option<String>,
        temperature: Option<f32>,
        top_k: Option<i32>,
        top_p: Option<f32>,
        presence_penalty: Option<f32>,
        frequency_penalty: Option<f32>,
        repeat_penalty: Option<f32>,
        penalty_last_n: Option<i32>,
        stop_tokens: Option<Vec<String>>,
    },
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Response { text: String, error: Option<String> },
    Error { message: String },
}

/// The `generate` request JSON for `model_name` with the model's own chat template and sampling.
pub fn build_generate_request(
    model_name: &str,
    model_path: &Path,
    system_prompt: &str,
    user_prompt: &str,
) -> anyhow::Result<String> {
    let model_def = models::get_model_by_name(model_name)
        .ok_or_else(|| anyhow::anyhow!("Unknown model: {}", model_name))?;
    let formatted_prompt = models::format_prompt(&model_def.template, system_prompt, user_prompt)?;
    let sampling = model_def.sampling.sanitize_for_llama_helper();
    let request = Request::Generate {
        prompt: formatted_prompt,
        max_tokens: Some(models::DEFAULT_MAX_TOKENS),
        context_size: Some(model_def.context_size),
        model_path: Some(model_path.to_string_lossy().to_string()),
        temperature: Some(sampling.temperature),
        top_k: Some(sampling.top_k),
        top_p: Some(sampling.top_p),
        presence_penalty: Some(sampling.presence_penalty),
        frequency_penalty: Some(sampling.frequency_penalty),
        repeat_penalty: Some(sampling.repeat_penalty),
        penalty_last_n: Some(sampling.penalty_last_n),
        stop_tokens: Some(sampling.stop_tokens),
    };
    Ok(serde_json::to_string(&request)?)
}

/// The text of a generator's response JSON, or its error.
pub fn parse_generate_response(response_json: &str) -> anyhow::Result<String> {
    let response: Response = serde_json::from_str(response_json)
        .map_err(|e| anyhow::anyhow!("Failed to parse response: {e}: {response_json}"))?;
    match response {
        Response::Response { text, error } => match error {
            Some(err) => Err(anyhow::anyhow!("Generation failed: {err}")),
            None => Ok(text),
        },
        Response::Error { message } => Err(anyhow::anyhow!("Sidecar error: {message}")),
    }
}

/// A generator that runs in this process (Swift's `SkjaldLlamaGenerator`). Blocking.
pub trait InProcessGenerator: Send + Sync {
    /// Request JSON and a request id in, response JSON out.
    fn generate(&self, request_json: String, request_id: String) -> Result<String, String>;
    /// Stops the `generate` with that id at its next token, or before it starts.
    fn cancel(&self, request_id: String);
}

/// `BuiltinGenerator` over an `InProcessGenerator`: model lookup, request, cancel and timeout.
pub struct InProcessBuiltin {
    pub generator: Arc<dyn InProcessGenerator>,
    pub app_data_dir: PathBuf,
}

impl BuiltinGenerator for InProcessBuiltin {
    fn generate<'a>(
        &'a self,
        model_name: &'a str,
        system_prompt: &'a str,
        user_prompt: &'a str,
        cancellation_token: Option<&'a CancellationToken>,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            if cancellation_token.is_some_and(|t| t.is_cancelled()) {
                return Err("Generation cancelled before starting".to_string());
            }
            let model_path = models::get_model_path(&self.app_data_dir, model_name).map_err(|e| e.to_string())?;
            if !model_path.exists() {
                return Err(format!(
                    "The on-device model ({}) is not downloaded yet. Open Settings to download it, or choose another model.",
                    model_name
                ));
            }
            let request_json = build_generate_request(model_name, &model_path, system_prompt, user_prompt)
                .map_err(|e| e.to_string())?;

            let _generating = GeneratingGuard::new();
            let id = uuid::Uuid::new_v4().to_string();
            let generator = self.generator.clone();
            let request_id = id.clone();
            let mut task = tokio::task::spawn_blocking(move || generator.generate(request_json, request_id));
            let timeout = tokio::time::sleep(Duration::from_secs(models::GENERATION_TIMEOUT_SECS));
            tokio::pin!(timeout);
            let never = CancellationToken::new();
            let token = cancellation_token.unwrap_or(&never);

            let stopped = tokio::select! {
                result = &mut task => {
                    let json = result
                        .map_err(|e| format!("On-device generation panicked: {e}"))?
                        .map_err(|e| format!("On-device generation failed: {e}"))?;
                    return parse_generate_response(&json).map_err(|e| e.to_string());
                }
                _ = token.cancelled() => "Generation cancelled by user",
                _ = &mut timeout => "Generation timed out",
            };
            log::warn!("{}; stopping the on-device model", stopped);
            self.generator.cancel(id);
            // It stops at the next token; wait so the model's memory is released.
            let _ = task.await;
            Err(stopped.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_text_and_errors() {
        assert_eq!(parse_generate_response(r#"{"type":"response","text":"hi","error":null}"#).unwrap(), "hi");
        assert!(parse_generate_response(r#"{"type":"response","text":"","error":"boom"}"#).is_err());
        assert!(parse_generate_response(r#"{"type":"error","message":"x"}"#).is_err());
        assert!(parse_generate_response("nope").is_err());
    }

    struct Fake;
    impl InProcessGenerator for Fake {
        fn generate(&self, request_json: String, _id: String) -> Result<String, String> {
            assert!(request_json.contains("\"type\":\"generate\""));
            Ok(r#"{"type":"response","text":"ok","error":null}"#.to_string())
        }
        fn cancel(&self, _id: String) {}
    }

    #[tokio::test]
    async fn missing_model_file_is_reported_before_generating() {
        let dir = tempfile::tempdir().unwrap();
        let b = InProcessBuiltin { generator: Arc::new(Fake), app_data_dir: dir.path().to_path_buf() };
        let name = models::get_default_model().name;
        let err = b.generate(&name, "s", "u", None).await.unwrap_err();
        assert!(err.contains("not downloaded") && err.contains("Settings"), "{err}");
    }
}
