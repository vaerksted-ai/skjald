//! The provider clients moved to `skjald_core::llm` so the native app shares them. What stays
//! here is the Tauri host's side of the seam: the built-in model runs through the
//! `llama-helper` sidecar (desktop) or the in-process generator (iOS), both behind
//! `summary_engine::generate_with_builtin`.

use skjald_core::llm::builtin::{BoxFuture, BuiltinGenerator};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

pub use skjald_core::llm::client::{
    build_openai_compat_chat_body, ollama_rejects_reasoning_effort, provider_name, LLMProvider, LlmCompletion,
};

/// `BuiltinGenerator` over the Tauri app's sidecar / in-process engine.
pub struct TauriBuiltin {
    pub app_data_dir: PathBuf,
}

impl BuiltinGenerator for TauriBuiltin {
    fn generate<'a>(
        &'a self,
        model_name: &'a str,
        system_prompt: &'a str,
        user_prompt: &'a str,
        cancellation_token: Option<&'a CancellationToken>,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            crate::summary::summary_engine::generate_with_builtin(
                &self.app_data_dir,
                model_name,
                system_prompt,
                user_prompt,
                cancellation_token,
            )
            .await
            .map_err(|e| e.to_string())
        })
    }
}
