// audio/transcription/hviske_provider.rs
//
// hviske (Danish) transcription provider, wrapping the ONNX engine.

use super::provider::{TranscriptionError, TranscriptionProvider, TranscriptResult};
use async_trait::async_trait;
use log::warn;
use std::sync::Arc;

pub struct HviskeProvider {
    engine: Arc<crate::hviske_engine::HviskeEngine>,
}

impl HviskeProvider {
    pub fn new(engine: Arc<crate::hviske_engine::HviskeEngine>) -> Self {
        Self { engine }
    }
}

#[async_trait]
impl TranscriptionProvider for HviskeProvider {
    async fn transcribe(
        &self,
        audio: Vec<f32>,
        language: Option<String>,
    ) -> std::result::Result<TranscriptResult, TranscriptionError> {
        // The model is Danish only; a language hint cannot change that.
        if let Some(lang) = language.as_deref().filter(|l| !matches!(*l, "auto" | "da")) {
            warn!("hviske only transcribes Danish - ignoring language preference '{}'", lang);
        }

        match self.engine.transcribe(audio, "da").await {
            Ok(text) => Ok(TranscriptResult {
                text,
                confidence: None,
                line_confidence: None,
                is_partial: false,
            }),
            Err(e) => Err(TranscriptionError::EngineFailed(e.to_string())),
        }
    }

    async fn is_model_loaded(&self) -> bool {
        self.engine.is_model_loaded()
    }

    async fn get_current_model(&self) -> Option<String> {
        self.engine.current_model()
    }

    fn provider_name(&self) -> &'static str {
        "hviske"
    }
}
