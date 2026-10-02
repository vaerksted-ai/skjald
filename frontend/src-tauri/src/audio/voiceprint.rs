// Voice enrollment: persists an averaged voice embedding for a speaker only
// when the user explicitly renames a diarized cluster (never for an
// anonymous, never-named speaker). diarization.rs uses the resulting
// centroid to auto-match that person's voice across future meetings.

use super::decoder::decode_audio_file;
use super::diarization::ensure_diarization_models;
use super::retranscription::find_audio_file;
use crate::database::models::Transcript;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::{SpeakersRepository, ME_SPEAKER_ID};
use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
use crate::state::AppState;
use anyhow::{anyhow, Result};
use log::info;
use sherpa_onnx::{SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime};
use uuid::Uuid;

// The voice-print arithmetic and the sherpa-onnx embedding helpers moved to skjald-core, where the
// native app shares them.
pub use skjald_core::engines::voiceprint::{
    average_embeddings, blob_to_embedding, compute_embedding, compute_embedding_chunked, cosine_similarity,
    embedding_to_blob, EMBEDDING_MODEL_NAME, MIN_ENROLLMENT_SECONDS, VOICE_MATCH_THRESHOLD,
};

/// Computes and persists a voiceprint sample for `speaker_id` from this
/// meeting's speech, then recomputes that speaker's cached centroid. Skips
/// silently (not an error) when there isn't enough speech for a reliable
/// embedding.
pub async fn enroll_speaker<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    speaker_id: String,
) -> Result<()> {
    // The fixed "Me" pseudo-speaker never has (or needs) a voiceprint -- silent
    // no-op, consistent with this function's existing "skip silently" convention
    // for insufficient speech.
    if speaker_id == ME_SPEAKER_ID {
        info!("Skipping voice enrollment for the fixed \"Me\" speaker");
        return Ok(());
    }

    // Settings › Privacy › "Remember voices" is off: no new voice print is stored.
    if !crate::voice_privacy::remember_voices(&app) {
        info!("Voice prints are switched off; not enrolling speaker {}", speaker_id);
        return Ok(());
    }

    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;
    let pool = app_state.db_manager.pool();

    // Phase 3's online-mode diarization pass already persists a sample for every
    // system-channel cluster during its initial run (see
    // `diarization::label_and_persist_clusters`), computed from the clean,
    // mic-free system-only audio. By the time a user renames a speaker here, that
    // audio is long deleted (transient by design) -- so if a sample already
    // exists for this (speaker, meeting) pair, there's nothing left to do.
    if SpeakerEmbeddingsRepository::sample_exists(pool, &speaker_id, &meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to check existing embedding sample: {}", e))?
    {
        info!(
            "Speaker {} already has an embedding sample for meeting {} -- skipping file-based enrollment",
            speaker_id, meeting_id
        );
        return Ok(());
    }

    let meeting = MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to load meeting: {}", e))?
        .ok_or_else(|| anyhow!("Meeting not found: {}", meeting_id))?;

    let folder_path = meeting
        .folder_path
        .ok_or_else(|| anyhow!("Meeting {} has no folder_path", meeting_id))?;
    let folder_path = PathBuf::from(folder_path);
    let audio_path = find_audio_file(&folder_path)?;

    let transcripts: Vec<Transcript> = sqlx::query_as::<_, Transcript>(
        "SELECT * FROM transcripts WHERE meeting_id = ? AND speaker_id = ? ORDER BY audio_start_time ASC",
    )
    .bind(&meeting_id)
    .bind(&speaker_id)
    .fetch_all(pool)
    .await
    .map_err(|e| anyhow!("Failed to fetch transcripts: {}", e))?;

    let windows: Vec<(f64, f64)> = transcripts
        .into_iter()
        .filter_map(|t| match (t.audio_start_time, t.audio_end_time) {
            (Some(start), Some(end)) if end > start => Some((start, end)),
            _ => None,
        })
        .collect();

    let total_seconds: f64 = windows.iter().map(|(start, end)| end - start).sum();
    if total_seconds < MIN_ENROLLMENT_SECONDS as f64 {
        info!(
            "Skipping voice enrollment for speaker {} in meeting {}: only {:.2}s of speech (need {:.2}s)",
            speaker_id, meeting_id, total_seconds, MIN_ENROLLMENT_SECONDS
        );
        return Ok(());
    }

    let path_for_decode = audio_path.clone();
    let decoded = tokio::task::spawn_blocking(move || decode_audio_file(&path_for_decode))
        .await
        .map_err(|e| anyhow!("Decode task panicked: {}", e))??;

    let samples = tokio::task::spawn_blocking(move || decoded.to_whisper_format())
        .await
        .map_err(|e| anyhow!("Resample task panicked: {}", e))?;

    let mut speech: Vec<f32> = Vec::new();
    for (start, end) in &windows {
        let start_idx = ((*start * 16000.0) as usize).min(samples.len());
        let end_idx = ((*end * 16000.0) as usize).min(samples.len());
        if end_idx > start_idx {
            speech.extend_from_slice(&samples[start_idx..end_idx]);
        }
    }

    let (_, embed_model_path) = ensure_diarization_models(&app, &meeting_id).await?;
    let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();

    let embedding = tokio::task::spawn_blocking(move || -> Result<Vec<f32>> {
        let config = SpeakerEmbeddingExtractorConfig {
            model: Some(embed_model_path_str),
            ..Default::default()
        };
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or_else(|| anyhow!("Failed to initialize speaker embedding extractor"))?;
        compute_embedding_chunked(&extractor, 16000, &speech)
            .ok_or_else(|| anyhow!("Failed to compute voice embedding"))
    })
    .await
    .map_err(|e| anyhow!("Embedding task panicked: {}", e))??;

    let blob = embedding_to_blob(&embedding);
    let sample_id = format!("embedding-{}", Uuid::new_v4());
    SpeakerEmbeddingsRepository::upsert_sample(
        pool,
        &sample_id,
        &speaker_id,
        &meeting_id,
        &blob,
        EMBEDDING_MODEL_NAME,
    )
    .await
    .map_err(|e| anyhow!("Failed to save voice embedding sample: {}", e))?;

    SpeakersRepository::recompute_centroid(pool, &speaker_id)
        .await
        .map_err(|e| anyhow!("Failed to recompute voiceprint centroid: {}", e))?;

    info!(
        "Enrolled voiceprint sample for speaker {} from meeting {} ({:.2}s of speech)",
        speaker_id, meeting_id, total_seconds
    );

    Ok(())
}
