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

pub const VOICE_MATCH_THRESHOLD: f32 = 0.75;
pub const MIN_ENROLLMENT_SECONDS: f32 = 1.5;
pub const EMBEDDING_MODEL_NAME: &str = "nemo_en_titanet_small";

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let norm_b = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a * norm_b)
}

pub fn embedding_to_blob(embedding: &[f32]) -> Vec<u8> {
    bytemuck::cast_slice(embedding).to_vec()
}

/// `bytemuck::pod_collect_to_vec` copies into an aligned buffer, so this is
/// safe even for a sqlx-returned `Vec<u8>` that isn't `f32`-aligned.
pub fn blob_to_embedding(blob: &[u8]) -> Result<Vec<f32>> {
    if blob.len() % std::mem::size_of::<f32>() != 0 {
        return Err(anyhow!(
            "Voiceprint blob length {} is not a multiple of f32 size",
            blob.len()
        ));
    }
    Ok(bytemuck::pod_collect_to_vec(blob))
}

pub fn average_embeddings(samples: &[Vec<f32>]) -> Vec<f32> {
    let Some(first) = samples.first() else {
        return Vec::new();
    };
    let mut sum = vec![0f32; first.len()];
    for sample in samples {
        for (acc, v) in sum.iter_mut().zip(sample.iter()) {
            *acc += v;
        }
    }
    let count = samples.len() as f32;
    for v in sum.iter_mut() {
        *v /= count;
    }
    sum
}

pub fn compute_embedding(
    extractor: &SpeakerEmbeddingExtractor,
    sample_rate: i32,
    audio: &[f32],
) -> Option<Vec<f32>> {
    let stream = extractor.create_stream()?;
    stream.accept_waveform(sample_rate, audio);
    stream.input_finished();
    if !extractor.is_ready(&stream) {
        return None;
    }
    extractor.compute(&stream)
}

/// Longest single audio span fed to the TitaNet embedding extractor per inference
/// call. sherpa-onnx's exported TitaNet graph has an internal masked-conv `Where`
/// node whose mask-length and activation-length calculations diverge on long
/// utterances -- observed in production as an onnxruntime broadcast error
/// (`12288 by 16745`, ~2-3 minutes of concatenated speech) that surfaces as an
/// uncatchable foreign exception across the Rust/C++ FFI boundary and aborts the
/// whole process. 30s is comfortably clear of that threshold.
const MAX_EMBEDDING_CHUNK_SECONDS: f32 = 30.0;

/// Same as `compute_embedding`, but splits `audio` into
/// `MAX_EMBEDDING_CHUNK_SECONDS`-sized chunks and averages the per-chunk
/// embeddings when it's longer than that. A speaker's total speech in a meeting
/// is unbounded (concatenated across every segment they spoke in), so call sites
/// should use this instead of `compute_embedding` directly -- see
/// `MAX_EMBEDDING_CHUNK_SECONDS` for why a single long call can crash the app.
/// Averaging chunk embeddings is the same combination strategy already used for
/// multi-sample voiceprint centroids (`average_embeddings`).
pub fn compute_embedding_chunked(
    extractor: &SpeakerEmbeddingExtractor,
    sample_rate: i32,
    audio: &[f32],
) -> Option<Vec<f32>> {
    let chunk_len = (MAX_EMBEDDING_CHUNK_SECONDS * sample_rate as f32) as usize;
    if chunk_len == 0 || audio.len() <= chunk_len {
        return compute_embedding(extractor, sample_rate, audio);
    }

    let chunk_embeddings: Vec<Vec<f32>> = audio
        .chunks(chunk_len)
        .filter_map(|chunk| compute_embedding(extractor, sample_rate, chunk))
        .collect();

    if chunk_embeddings.is_empty() {
        return None;
    }

    Some(average_embeddings(&chunk_embeddings))
}

/// Naming a voice that diarization already stored a sample for (it keeps one per new voice, without
/// a voice print, because the audio is deleted before anyone names anyone): average it into the
/// voice's voice print now, so later meetings can recognise it. False when there is no stored sample
/// for this voice in this meeting.
pub async fn activate_stored_sample(pool: &sqlx::SqlitePool, speaker_id: &str, meeting_id: &str) -> Result<bool> {
    if !SpeakerEmbeddingsRepository::sample_exists(pool, speaker_id, meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to check existing embedding sample: {}", e))?
    {
        return Ok(false);
    }
    SpeakersRepository::recompute_centroid(pool, speaker_id)
        .await
        .map_err(|e| anyhow!("Failed to activate the voice print: {}", e))?;
    Ok(true)
}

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
    if activate_stored_sample(pool, &speaker_id, &meeting_id).await? {
        info!(
            "Speaker {} already has an embedding sample for meeting {} -- activated it, skipping file-based enrollment",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cosine_similarity_identical_vectors() {
        let a = vec![1.0, 2.0, 3.0];
        assert!((cosine_similarity(&a, &a) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn test_cosine_similarity_orthogonal_vectors() {
        let a = vec![1.0, 0.0];
        let b = vec![0.0, 1.0];
        assert!(cosine_similarity(&a, &b).abs() < 1e-6);
    }

    #[test]
    fn test_cosine_similarity_mismatched_lengths() {
        let a = vec![1.0, 2.0];
        let b = vec![1.0, 2.0, 3.0];
        assert_eq!(cosine_similarity(&a, &b), 0.0);
    }

    #[test]
    fn test_cosine_similarity_zero_vector() {
        let a = vec![0.0, 0.0];
        let b = vec![1.0, 2.0];
        assert_eq!(cosine_similarity(&a, &b), 0.0);
    }

    #[test]
    fn test_embedding_blob_round_trip() {
        let embedding = vec![0.1f32, -0.5, 3.25, 100.0];
        let blob = embedding_to_blob(&embedding);
        let round_tripped = blob_to_embedding(&blob).unwrap();
        assert_eq!(embedding, round_tripped);
    }

    #[test]
    fn test_blob_to_embedding_rejects_misaligned_length() {
        let blob = vec![0u8, 1, 2];
        assert!(blob_to_embedding(&blob).is_err());
    }

    #[test]
    fn test_average_embeddings() {
        let samples = vec![vec![1.0, 1.0], vec![3.0, 5.0]];
        assert_eq!(average_embeddings(&samples), vec![2.0, 3.0]);
    }

    #[test]
    fn test_average_embeddings_empty() {
        let samples: Vec<Vec<f32>> = Vec::new();
        assert_eq!(average_embeddings(&samples), Vec::<f32>::new());
    }
}
