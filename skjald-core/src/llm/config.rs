//! The model the person configured for outcomes (and Ask), read from the `settings` row.
//!
//! Read-only mirror of `SettingsRepository::get_model_config` / `get_api_key` /
//! `get_custom_openai_config` in the Tauri crate (the settings workstream owns the writers).

use crate::custom_openai::CustomOpenAIConfig;
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, PartialEq)]
pub struct ModelConfig {
    pub provider: String,
    pub model: String,
    pub ollama_endpoint: Option<String>,
}

pub async fn get_model_config(pool: &SqlitePool) -> Result<Option<ModelConfig>, sqlx::Error> {
    let row = sqlx::query("SELECT provider, model, ollamaEndpoint FROM settings LIMIT 1")
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| ModelConfig {
        provider: r.get("provider"),
        model: r.get("model"),
        ollama_endpoint: r.get("ollamaEndpoint"),
    }))
}

/// The stored key for a cloud provider; `None` when there is none (or the provider has no key).
pub async fn get_api_key(pool: &SqlitePool, provider: &str) -> Result<Option<String>, sqlx::Error> {
    let column = match provider {
        "openai" => "openaiApiKey",
        "ollama" => "ollamaApiKey",
        "groq" => "groqApiKey",
        "claude" => "anthropicApiKey",
        "openrouter" => "openRouterApiKey",
        "builtin-ai" => return Ok(None),
        "custom-openai" => {
            return Ok(get_custom_openai_config(pool).await?.and_then(|c| c.api_key));
        }
        other => return Err(sqlx::Error::Protocol(format!("Invalid provider: {other}"))),
    };
    sqlx::query_scalar(&format!("SELECT {column} FROM settings WHERE id = '1' LIMIT 1"))
        .fetch_optional(pool)
        .await
}

pub async fn get_custom_openai_config(pool: &SqlitePool) -> Result<Option<CustomOpenAIConfig>, sqlx::Error> {
    let row = sqlx::query("SELECT customOpenAIConfig FROM settings WHERE id = '1' LIMIT 1")
        .fetch_optional(pool)
        .await?;
    let Some(row) = row else { return Ok(None) };
    let json: Option<String> = row.get("customOpenAIConfig");
    match json {
        Some(json) => serde_json::from_str(&json)
            .map(Some)
            .map_err(|e| sqlx::Error::Protocol(format!("Invalid JSON in customOpenAIConfig: {e}"))),
        None => Ok(None),
    }
}

/// True when the configured provider sends text off the device (everything but the built-in
/// model and an Ollama server the person runs themselves on this machine).
pub fn provider_leaves_device(provider: &str, ollama_endpoint: Option<&str>) -> bool {
    match provider.to_ascii_lowercase().as_str() {
        "builtin-ai" | "local-llama" | "localllama" => false,
        // No endpoint means the default, http://localhost:11434.
        "ollama" => ollama_endpoint
            .map(|e| !(e.contains("localhost") || e.contains("127.0.0.1") || e.contains("[::1]")))
            .unwrap_or(false),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn reads_the_settings_row() {
        let pool = test_pool().await;
        assert_eq!(get_model_config(&pool).await.unwrap(), None);
        sqlx::query("INSERT INTO settings (id, provider, model, whisperModel, groqApiKey) VALUES ('1','groq','llama','large-v3','k')")
            .execute(&pool)
            .await
            .unwrap();
        let c = get_model_config(&pool).await.unwrap().unwrap();
        assert_eq!((c.provider.as_str(), c.model.as_str()), ("groq", "llama"));
        assert_eq!(get_api_key(&pool, "groq").await.unwrap().as_deref(), Some("k"));
        assert_eq!(get_api_key(&pool, "builtin-ai").await.unwrap(), None);
        assert!(get_api_key(&pool, "nope").await.is_err());
    }

    #[test]
    fn what_leaves_the_device() {
        assert!(!provider_leaves_device("builtin-ai", None));
        assert!(!provider_leaves_device("ollama", Some("http://localhost:11434")));
        assert!(provider_leaves_device("ollama", Some("http://10.0.0.5:11434")));
        assert!(provider_leaves_device("claude", None));
    }
}
