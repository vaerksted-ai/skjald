// Speaker diarization: a post-hoc batch job that clusters a meeting's mixed
// mic+system audio into "Speaker N" labels and attaches them to transcript rows.
// Runs once per meeting after recording stops -- not a persistent engine like
// Whisper/Parakeet, so a fresh OfflineSpeakerDiarization instance is created,
// used, and dropped per job (see SPEAKER_DIARIZATION_PLAN.md for the full roadmap).

use super::decoder::decode_audio_file;
use super::retranscription::find_audio_file;
use super::voiceprint;
use crate::database::models::{Speaker, Transcript};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::SpeakersRepository;
use crate::database::repositories::speaker_embeddings::SpeakerEmbeddingsRepository;
use crate::state::AppState;
use anyhow::{anyhow, Result};
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig,
    SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use uuid::Uuid;

const SEGMENTATION_ARCHIVE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2";
const SEGMENTATION_DIR_NAME: &str = "sherpa-onnx-pyannote-segmentation-3-0";
const SEGMENTATION_MODEL_FILE: &str = "model.onnx";

const EMBEDDING_MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/nemo_en_titanet_small.onnx";
const EMBEDDING_MODEL_FILE: &str = "nemo_en_titanet_small.onnx";

/// Global flag to track if diarization is in progress (single-flight job).
static DIARIZATION_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// RAII guard for DIARIZATION_IN_PROGRESS, mirroring RetranscriptionGuard.
struct DiarizationGuard;

impl DiarizationGuard {
    fn acquire() -> Result<Self, String> {
        if DIARIZATION_IN_PROGRESS
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Diarization already in progress".to_string());
        }
        Ok(DiarizationGuard)
    }
}

impl Drop for DiarizationGuard {
    fn drop(&mut self) {
        DIARIZATION_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

pub fn is_diarization_in_progress() -> bool {
    DIARIZATION_IN_PROGRESS.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationProgress {
    pub meeting_id: String,
    pub stage: String,
    pub progress_percentage: u32,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationComplete {
    pub meeting_id: String,
    pub speaker_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiarizationError {
    pub meeting_id: String,
    pub error: String,
}

fn emit_progress<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    stage: &str,
    progress: u32,
    message: &str,
) {
    let _ = app.emit(
        "diarization-progress",
        DiarizationProgress {
            meeting_id: meeting_id.to_string(),
            stage: stage.to_string(),
            progress_percentage: progress,
            message: message.to_string(),
        },
    );
}

fn diarization_models_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    let app_data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| anyhow!("Failed to resolve app data dir: {}", e))?;
    let dir = app_data_dir.join("models").join("diarization");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

async fn download_file(url: &str, dest: &Path) -> Result<()> {
    let response = reqwest::get(url).await?.error_for_status()?;
    let bytes = response.bytes().await?;
    let tmp = dest.with_extension("part");
    tokio::fs::write(&tmp, &bytes).await?;
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}

/// Downloads and extracts the fixed segmentation+embedding model pair if not
/// already present, returning (segmentation_model_path, embedding_model_path).
pub(crate) async fn ensure_diarization_models<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<(PathBuf, PathBuf)> {
    let models_dir = diarization_models_dir(app)?;

    let seg_model_path = models_dir
        .join(SEGMENTATION_DIR_NAME)
        .join(SEGMENTATION_MODEL_FILE);
    if !seg_model_path.exists() {
        emit_progress(
            app,
            meeting_id,
            "downloading_models",
            0,
            "Downloading speaker segmentation model...",
        );
        let archive_path = models_dir.join("segmentation.tar.bz2");
        download_file(SEGMENTATION_ARCHIVE_URL, &archive_path).await?;

        let extract_dir = models_dir.clone();
        let archive_path_for_extract = archive_path.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let file = std::fs::File::open(&archive_path_for_extract)?;
            let decompressed = bzip2::read::BzDecoder::new(file);
            let mut archive = tar::Archive::new(decompressed);
            archive.unpack(&extract_dir)?;
            Ok(())
        })
        .await
        .map_err(|e| anyhow!("Extract task panicked: {}", e))??;

        let _ = std::fs::remove_file(&archive_path);

        if !seg_model_path.exists() {
            return Err(anyhow!(
                "Segmentation model archive did not contain expected file: {}",
                seg_model_path.display()
            ));
        }
    }

    let embed_model_path = models_dir.join(EMBEDDING_MODEL_FILE);
    if !embed_model_path.exists() {
        emit_progress(
            app,
            meeting_id,
            "downloading_models",
            10,
            "Downloading speaker embedding model...",
        );
        download_file(EMBEDDING_MODEL_URL, &embed_model_path).await?;
    }

    Ok((seg_model_path, embed_model_path))
}

/// Assigns each `(id, start, end)` transcript row to the diarization segment
/// with maximum time overlap. Falls back to the nearest segment by start-time
/// distance when a row falls entirely in a gap between segments (VAD found
/// speech where diarization found silence). Rows without timing info are
/// skipped -- they can't be matched to a segment.
fn assign_speakers_to_transcripts(
    transcripts: &[(String, Option<f64>, Option<f64>)],
    segments: &[(f32, f32, i32)],
) -> Vec<(String, i32)> {
    let mut assignments = Vec::with_capacity(transcripts.len());

    for (id, start, end) in transcripts {
        let (Some(t_start), Some(t_end)) = (*start, *end) else {
            continue;
        };

        let mut best_overlap = 0.0f64;
        let mut best_speaker: Option<i32> = None;
        for (s_start, s_end, speaker) in segments {
            let overlap = t_end.min(*s_end as f64) - t_start.max(*s_start as f64);
            if overlap > 0.0 && overlap > best_overlap {
                best_overlap = overlap;
                best_speaker = Some(*speaker);
            }
        }

        if best_speaker.is_none() {
            let mut best_distance = f64::INFINITY;
            for (s_start, _s_end, speaker) in segments {
                let distance = (t_start - *s_start as f64).abs();
                if distance < best_distance {
                    best_distance = distance;
                    best_speaker = Some(*speaker);
                }
            }
        }

        if let Some(speaker) = best_speaker {
            assignments.push((id.clone(), speaker));
        }
    }

    assignments
}

/// Finds the enrolled speaker whose voiceprint centroid is most similar to
/// `cluster_embedding`, if any exceed `voiceprint::VOICE_MATCH_THRESHOLD`.
/// Uses a manual best-tracking loop (rather than `Iterator::max_by`) to avoid
/// relying on MSRV-sensitive helpers like `Option::is_none_or`.
fn find_best_voice_match<'a>(
    cluster_embedding: &[f32],
    enrolled: &'a [Speaker],
) -> Option<(&'a Speaker, f32)> {
    let mut best: Option<(&Speaker, f32)> = None;

    for speaker in enrolled {
        let Some(voiceprint_blob) = speaker.voiceprint.as_ref() else {
            continue;
        };
        let Ok(stored_embedding) = voiceprint::blob_to_embedding(voiceprint_blob) else {
            continue;
        };

        let score = voiceprint::cosine_similarity(cluster_embedding, &stored_embedding);
        let is_better = match best {
            Some((_, best_score)) => score > best_score,
            None => true,
        };
        if is_better {
            best = Some((speaker, score));
        }
    }

    best.filter(|(_, score)| *score >= voiceprint::VOICE_MATCH_THRESHOLD)
}

/// Runs diarization for a meeting: acquires the single-flight guard, does the
/// work, and always emits `diarization-complete`/`diarization-error`.
pub async fn run_diarization<R: Runtime>(app: AppHandle<R>, meeting_id: String) -> Result<()> {
    let _guard = DiarizationGuard::acquire().map_err(|e| anyhow!(e))?;

    let result = run_diarization_inner(&app, &meeting_id).await;

    match &result {
        Ok(speaker_count) => {
            let _ = app.emit(
                "diarization-complete",
                DiarizationComplete {
                    meeting_id: meeting_id.clone(),
                    speaker_count: *speaker_count,
                },
            );
        }
        Err(e) => {
            error!("Diarization failed for meeting {}: {}", meeting_id, e);
            let _ = app.emit(
                "diarization-error",
                DiarizationError {
                    meeting_id: meeting_id.clone(),
                    error: e.to_string(),
                },
            );
        }
    }

    result.map(|_| ())
}

async fn run_diarization_inner<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<usize> {
    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;
    let pool = app_state.db_manager.pool();

    emit_progress(app, meeting_id, "locating_audio", 0, "Locating meeting audio...");

    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to load meeting: {}", e))?
        .ok_or_else(|| anyhow!("Meeting not found: {}", meeting_id))?;

    let folder_path = meeting
        .folder_path
        .ok_or_else(|| anyhow!("Meeting {} has no folder_path", meeting_id))?;
    let folder_path = PathBuf::from(folder_path);
    let audio_path = find_audio_file(&folder_path)?;

    emit_progress(app, meeting_id, "decoding", 10, "Decoding audio file...");

    let path_for_decode = audio_path.clone();
    let decoded = tokio::task::spawn_blocking(move || decode_audio_file(&path_for_decode))
        .await
        .map_err(|e| anyhow!("Decode task panicked: {}", e))??;

    let samples = tokio::task::spawn_blocking(move || decoded.to_whisper_format())
        .await
        .map_err(|e| anyhow!("Resample task panicked: {}", e))?;

    info!(
        "Decoded {} samples for diarization on meeting {}",
        samples.len(),
        meeting_id
    );

    let (seg_model_path, embed_model_path) = ensure_diarization_models(app, meeting_id).await?;

    emit_progress(app, meeting_id, "diarizing", 30, "Identifying speakers...");

    // Only enrolled (previously-named) speakers are matching candidates; if
    // none exist yet, skip the extra embedding pass entirely.
    let enrolled = SpeakersRepository::get_enrolled_speakers(pool)
        .await
        .map_err(|e| anyhow!("Failed to load enrolled speakers: {}", e))?;
    let need_embeddings = !enrolled.is_empty();

    let seg_model_path_str = seg_model_path.to_string_lossy().into_owned();
    let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();
    let embed_model_path_for_matching = embed_model_path.to_string_lossy().into_owned();
    let meeting_id_owned = meeting_id.to_string();

    let (segments, cluster_embeddings) = tokio::task::spawn_blocking(
        move || -> Result<(Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>)> {
            let config = OfflineSpeakerDiarizationConfig {
                segmentation: OfflineSpeakerSegmentationModelConfig {
                    pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                        model: Some(seg_model_path_str),
                    },
                    ..Default::default()
                },
                embedding: SpeakerEmbeddingExtractorConfig {
                    model: Some(embed_model_path_str),
                    ..Default::default()
                },
                clustering: FastClusteringConfig {
                    num_clusters: -1,
                    threshold: 0.5,
                },
                ..Default::default()
            };

            let sd = OfflineSpeakerDiarization::create(&config).ok_or_else(|| {
                anyhow!(
                    "Failed to initialize offline speaker diarization for meeting {}",
                    meeting_id_owned
                )
            })?;

            let result = sd.process(&samples).ok_or_else(|| {
                anyhow!(
                    "Diarization failed to process audio for meeting {}",
                    meeting_id_owned
                )
            })?;

            let segments: Vec<(f32, f32, i32)> = result
                .sort_by_start_time()
                .into_iter()
                .map(|s| (s.start, s.end, s.speaker))
                .collect();

            // Only computed when there's at least one enrolled speaker to match
            // against -- an anonymous, never-named cluster never gets fingerprinted.
            let mut cluster_embeddings: HashMap<i32, Vec<f32>> = HashMap::new();
            if need_embeddings && !segments.is_empty() {
                let mut cluster_ranges: HashMap<i32, Vec<(usize, usize)>> = HashMap::new();
                for (start, end, speaker) in &segments {
                    let start_idx = ((*start as f64 * 16000.0) as usize).min(samples.len());
                    let end_idx = ((*end as f64 * 16000.0) as usize).min(samples.len());
                    if end_idx > start_idx {
                        cluster_ranges
                            .entry(*speaker)
                            .or_default()
                            .push((start_idx, end_idx));
                    }
                }

                let extractor_config = SpeakerEmbeddingExtractorConfig {
                    model: Some(embed_model_path_for_matching),
                    ..Default::default()
                };
                if let Some(extractor) = SpeakerEmbeddingExtractor::create(&extractor_config) {
                    for (speaker, ranges) in &cluster_ranges {
                        let total_samples: usize =
                            ranges.iter().map(|(start, end)| end - start).sum();
                        if (total_samples as f32 / 16000.0) < voiceprint::MIN_ENROLLMENT_SECONDS {
                            continue;
                        }

                        let mut concatenated = Vec::with_capacity(total_samples);
                        for (start, end) in ranges {
                            concatenated.extend_from_slice(&samples[*start..*end]);
                        }

                        if let Some(embedding) =
                            voiceprint::compute_embedding(&extractor, 16000, &concatenated)
                        {
                            cluster_embeddings.insert(*speaker, embedding);
                        }
                    }
                } else {
                    warn!(
                        "Failed to initialize speaker embedding extractor for voice matching on meeting {}",
                        meeting_id_owned
                    );
                }
            }

            Ok((segments, cluster_embeddings))
        },
    )
    .await
    .map_err(|e| anyhow!("Diarization task panicked: {}", e))??;

    if segments.is_empty() {
        return Err(anyhow!(
            "Diarization produced no segments for meeting {}",
            meeting_id
        ));
    }

    emit_progress(app, meeting_id, "labeling", 70, "Labeling speakers...");

    // Stable "Speaker N" labeling by first-appearance order (whoever speaks first is "Speaker 1").
    let mut cluster_order: Vec<i32> = Vec::new();
    for (_, _, speaker) in &segments {
        if !cluster_order.contains(speaker) {
            cluster_order.push(*speaker);
        }
    }

    let mut speaker_ids: HashMap<i32, String> = HashMap::new();
    let mut next_new_speaker_number = 1usize;
    for cluster in &cluster_order {
        let matched = match cluster_embeddings.get(cluster) {
            Some(cluster_embedding) => find_best_voice_match(cluster_embedding, &enrolled),
            None => None,
        };

        let speaker_id = if let Some((matched_speaker, score)) = matched {
            info!(
                "Matched cluster {} in meeting {} to existing speaker {} (score {:.3})",
                cluster, meeting_id, matched_speaker.display_name, score
            );

            // Reinforcement: the comparison embedding was already computed above,
            // so persisting a new sample + recomputing the centroid is nearly free.
            if let Some(cluster_embedding) = cluster_embeddings.get(cluster) {
                let sample_id = format!("embedding-{}", Uuid::new_v4());
                let blob = voiceprint::embedding_to_blob(cluster_embedding);
                if let Err(e) = SpeakerEmbeddingsRepository::upsert_sample(
                    pool,
                    &sample_id,
                    &matched_speaker.id,
                    meeting_id,
                    &blob,
                    voiceprint::EMBEDDING_MODEL_NAME,
                )
                .await
                {
                    warn!(
                        "Failed to persist reinforcement sample for speaker {}: {}",
                        matched_speaker.id, e
                    );
                }
                if let Err(e) =
                    SpeakersRepository::recompute_centroid(pool, &matched_speaker.id).await
                {
                    warn!(
                        "Failed to recompute centroid for speaker {}: {}",
                        matched_speaker.id, e
                    );
                }
            }

            matched_speaker.id.clone()
        } else {
            let speaker_id = format!("speaker-{}", Uuid::new_v4());
            let display_name = format!("Speaker {}", next_new_speaker_number);
            next_new_speaker_number += 1;
            SpeakersRepository::create_speaker(pool, &speaker_id, &display_name)
                .await
                .map_err(|e| anyhow!("Failed to create speaker row: {}", e))?;
            speaker_id
        };

        speaker_ids.insert(*cluster, speaker_id);
    }

    emit_progress(app, meeting_id, "assigning", 85, "Assigning speakers to transcript...");

    let transcripts: Vec<Transcript> = sqlx::query_as::<_, Transcript>(
        "SELECT * FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time ASC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(|e| anyhow!("Failed to fetch transcripts: {}", e))?;

    let transcript_windows: Vec<(String, Option<f64>, Option<f64>)> = transcripts
        .into_iter()
        .map(|t| (t.id, t.audio_start_time, t.audio_end_time))
        .collect();

    let cluster_assignments = assign_speakers_to_transcripts(&transcript_windows, &segments);

    let assignments: Vec<(String, String)> = cluster_assignments
        .into_iter()
        .filter_map(|(transcript_id, cluster)| {
            speaker_ids
                .get(&cluster)
                .map(|speaker_id| (transcript_id, speaker_id.clone()))
        })
        .collect();

    let assigned_count = SpeakersRepository::assign_transcript_speakers(pool, &assignments)
        .await
        .map_err(|e| anyhow!("Failed to assign speakers to transcripts: {}", e))?;

    info!(
        "Diarization complete for meeting {}: {} speakers, {} transcript rows labeled",
        meeting_id,
        cluster_order.len(),
        assigned_count
    );

    emit_progress(app, meeting_id, "complete", 100, "Diarization complete");

    Ok(cluster_order.len())
}

// Tauri commands

#[tauri::command]
pub async fn start_diarization<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<(), String> {
    if DIARIZATION_IN_PROGRESS.load(Ordering::SeqCst) {
        info!(
            "Diarization already in progress, ignoring request for meeting {}",
            meeting_id
        );
        return Ok(());
    }

    tauri::async_runtime::spawn(async move {
        let meeting_id_for_log = meeting_id.clone();
        if let Err(e) = run_diarization(app, meeting_id).await {
            error!("Diarization failed for meeting {}: {}", meeting_id_for_log, e);
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_assign_speakers_max_overlap() {
        // Transcript row [0, 5] overlaps segment A [0,3] by 3s and segment B [3,6] by 2s -> picks A.
        let transcripts = vec![("t1".to_string(), Some(0.0), Some(5.0))];
        let segments = vec![(0.0f32, 3.0f32, 0i32), (3.0f32, 6.0f32, 1i32)];

        let assignments = assign_speakers_to_transcripts(&transcripts, &segments);

        assert_eq!(assignments, vec![("t1".to_string(), 0)]);
    }

    #[test]
    fn test_assign_speakers_spanning_two_turns_picks_larger_overlap() {
        // Transcript row [2, 10] overlaps segment A [0,3] by 1s and segment B [3,12] by 7s -> picks B.
        let transcripts = vec![("t1".to_string(), Some(2.0), Some(10.0))];
        let segments = vec![(0.0f32, 3.0f32, 0i32), (3.0f32, 12.0f32, 1i32)];

        let assignments = assign_speakers_to_transcripts(&transcripts, &segments);

        assert_eq!(assignments, vec![("t1".to_string(), 1)]);
    }

    #[test]
    fn test_assign_speakers_fallback_to_nearest_when_no_overlap() {
        // Transcript row [10, 11] falls in a gap between segments [0,5] and [20,25] -> nearest by start distance.
        let transcripts = vec![("t1".to_string(), Some(10.0), Some(11.0))];
        let segments = vec![(0.0f32, 5.0f32, 0i32), (20.0f32, 25.0f32, 1i32)];

        let assignments = assign_speakers_to_transcripts(&transcripts, &segments);

        // |10-0|=10 vs |10-20|=10 -- tie goes to whichever is found first (segment 0).
        assert_eq!(assignments, vec![("t1".to_string(), 0)]);
    }

    #[test]
    fn test_assign_speakers_fallback_picks_closer_segment() {
        let transcripts = vec![("t1".to_string(), Some(18.0), Some(19.0))];
        let segments = vec![(0.0f32, 5.0f32, 0i32), (20.0f32, 25.0f32, 1i32)];

        let assignments = assign_speakers_to_transcripts(&transcripts, &segments);

        // |18-0|=18 vs |18-20|=2 -- segment 1 is closer.
        assert_eq!(assignments, vec![("t1".to_string(), 1)]);
    }

    #[test]
    fn test_assign_speakers_skips_rows_without_timing() {
        let transcripts = vec![
            ("t1".to_string(), None, None),
            ("t2".to_string(), Some(0.0), Some(1.0)),
        ];
        let segments = vec![(0.0f32, 2.0f32, 0i32)];

        let assignments = assign_speakers_to_transcripts(&transcripts, &segments);

        assert_eq!(assignments, vec![("t2".to_string(), 0)]);
    }

    #[test]
    fn test_diarization_guard_single_flight() {
        DIARIZATION_IN_PROGRESS.store(false, Ordering::SeqCst);

        let guard = DiarizationGuard::acquire();
        assert!(guard.is_ok());
        assert!(is_diarization_in_progress());

        let second = DiarizationGuard::acquire();
        assert!(second.is_err());

        drop(guard);
        assert!(!is_diarization_in_progress());
    }
}
