//! The ONNX-based engines: Parakeet speech-to-text, speaker diarization and voice prints.
//!
//! Owned by the "engines-onnx" workstream. The inference halves moved here from the Tauri crate
//! (`parakeet_engine/model.rs`, `audio/diarization.rs`, `audio/voiceprint.rs`), which re-exports
//! them. They pull in native libraries (ONNX Runtime, sherpa-onnx), so they sit behind cargo
//! features and the core builds without them:
//!
//! * `parakeet`: [`parakeet::ParakeetEngine`], a [`crate::recording::Transcriber`] and an
//!   [`crate::importing::ImportEngine`]
//! * `diarization`: model download, offline clustering, [`voiceprint::enroll_speaker`]
//!
//! Always built: the audio decoder ([`audio16k`]), the voice-print arithmetic and everything in
//! [`diarization`] that works on a clustering rather than on audio, so the rules are tested
//! without a model.

pub mod audio16k;
pub mod confidence;
pub mod diarization;
#[cfg(feature = "parakeet")]
pub mod parakeet;
pub mod voiceprint;

use crate::host::Host;
use std::sync::{Arc, OnceLock};
use sqlx::SqlitePool;

/// Set by a host whose ONNX Runtime failed to initialise (the Windows build loads it
/// dynamically); the Parakeet model refuses to load and says why, instead of crashing.
static ONNX_RUNTIME_INIT_ERROR: OnceLock<String> = OnceLock::new();

pub fn record_onnx_runtime_failure(error: String) {
    let _ = ONNX_RUNTIME_INIT_ERROR.set(error);
}

pub fn ensure_onnx_runtime_available() -> anyhow::Result<()> {
    if let Some(error) = ONNX_RUNTIME_INIT_ERROR.get() {
        anyhow::bail!("{error}");
    }
    Ok(())
}

/// The speech-to-text engine the person chose, `(provider, model)`: `("parakeet", "...")` or
/// `("localWhisper", "...")`. `None` before onboarding saved a choice.
pub async fn saved_transcript_choice(pool: &SqlitePool) -> Option<(String, String)> {
    sqlx::query_as("SELECT provider, model FROM transcript_settings WHERE id = '1'").fetch_optional(pool).await.ok().flatten()
}

/// Called by the recording engine after Stop has saved a take, and by the importer after an audio
/// import has saved its session: starts the post-processing the ONNX engines do (speaker
/// diarization) in the background and returns at once. A no-op in a build without them.
pub fn after_session_saved(host: Arc<dyn Host>, pool: SqlitePool, meeting_id: &str) {
    diarization::spawn_after_save(host, pool, meeting_id.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;

    #[tokio::test]
    async fn the_saved_choice_is_read_back_and_absent_before_onboarding() {
        let pool = test_pool().await;
        assert_eq!(saved_transcript_choice(&pool).await, None);
        sqlx::query("INSERT INTO transcript_settings (id, provider, model) VALUES ('1', 'parakeet', 'parakeet-tdt-0.6b-v3-int8')")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            saved_transcript_choice(&pool).await,
            Some(("parakeet".to_string(), "parakeet-tdt-0.6b-v3-int8".to_string()))
        );
    }

    #[test]
    fn a_host_that_failed_to_start_onnx_runtime_blocks_the_model_with_its_reason() {
        // The cell is process-wide and set once; this is the only test that sets it.
        assert!(ensure_onnx_runtime_available().is_ok());
        record_onnx_runtime_failure("onnxruntime.dll missing".to_string());
        assert_eq!(ensure_onnx_runtime_available().unwrap_err().to_string(), "onnxruntime.dll missing");
    }
}
