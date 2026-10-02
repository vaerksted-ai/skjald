// Speaker diarization: a post-hoc batch job that clusters a meeting's mixed
// mic+system audio into "Speaker N" labels and attaches them to transcript rows.
// Runs once per meeting after recording stops -- not a persistent engine like
// Whisper/Parakeet, so a fresh OfflineSpeakerDiarization instance is created,
// used, and dropped per job (see SPEAKER_DIARIZATION_PLAN.md for the full roadmap).

use super::decoder::decode_audio_file;
use super::retranscription::find_audio_file;
use super::transient_sink;
use super::vad;
use super::voiceprint;
use crate::database::models::{Speaker, Transcript};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::{SpeakersRepository, ME_SPEAKER_ID};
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
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use uuid::Uuid;

/// Sentinel cluster id for the "Me" (mic-only, VAD-only) segments in an online-meeting
/// diarization run. Never produced by sherpa-onnx's own clustering, which only emits
/// speaker ids `>= 0`.
const ME_CLUSTER_ID: i32 = -1;

/// Cosine-similarity threshold for merging two clusters produced by the *same*
/// diarization run into a single speaker. Deliberately looser than
/// `voiceprint::VOICE_MATCH_THRESHOLD` (which gates matching a voice *across*
/// different recordings): same-session clusters share mic/room/codec conditions,
/// so a conversational pause or brief noise burst can split one real speaker's
/// turns across two pyannote clusters whose embeddings score lower than a
/// same-person match normally would. Tuned against a real over-segmented
/// meeting where two clusters later confirmed to be the same speaker measured
/// ~0.71 cosine similarity -- just under the cross-meeting 0.75 threshold.
const INTRA_MEETING_MERGE_THRESHOLD: f32 = 0.6;

/// A cluster with less speech than this (seconds) *and* less than
/// `SLIVER_MAX_SHARE` of all speech is treated as noise, not a participant:
/// a cough, a chair, a breath or a few mis-clustered syllables. It is folded
/// into the nearest real speaker. A one-person recording used to come back as
/// "95% / 2% / 2%" because these slivers were kept as speakers of their own.
const SLIVER_MAX_SECONDS: f32 = 3.0;
const SLIVER_MAX_SHARE: f32 = 0.10;

const SEGMENTATION_ARCHIVE_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2";
const SEGMENTATION_DIR_NAME: &str = "sherpa-onnx-pyannote-segmentation-3-0";
const SEGMENTATION_MODEL_FILE: &str = "model.onnx";

const EMBEDDING_MODEL_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/nemo_en_titanet_small.onnx";
const EMBEDDING_MODEL_FILE: &str = "nemo_en_titanet_small.onnx";

/// Global flag to track if diarization is in progress (single-flight job).
static DIARIZATION_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// RAII guard for DIARIZATION_IN_PROGRESS, mirroring RetranscriptionGuard.
/// `pub(crate)` rather than private because it now appears in `run_diarization`'s
/// public signature -- callers outside this module can't construct one, only
/// hold/pass the one `start_diarization` or `reconcile_stale_diarization_on_startup`
/// already acquired.
pub(crate) struct DiarizationGuard;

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

/// Reconciles crash-stale `diarization_status = 'running'` rows at startup
/// (see `MeetingsRepository::sweep_stale_diarization_status`), holding the
/// single-flight guard for the query's duration so it can never race a
/// genuinely in-progress *this-session* diarization job into a bogus
/// `failed`: a row can only be at `running` while some caller holds this same
/// guard, so holding it here guarantees no such job is concurrently live.
/// Failing to acquire the guard means a diarization job is already running --
/// not reachable in practice, since nothing can call `start_diarization`
/// before app setup returns -- and is treated as "nothing to sweep this run"
/// rather than an error, since a still-stale row gets swept on the next
/// app start.
pub async fn reconcile_stale_diarization_on_startup(
    pool: &SqlitePool,
) -> Result<Vec<String>, sqlx::Error> {
    let _guard = match DiarizationGuard::acquire() {
        Ok(guard) => guard,
        Err(_) => {
            warn!("Skipping startup diarization sweep: a diarization job is already in progress");
            return Ok(Vec::new());
        }
    };

    MeetingsRepository::sweep_stale_diarization_status(pool).await
}

/// Starts diarization again for a meeting the last run left at `running`, once the models are
/// there and no other diarization is running. Returns false when it could not be started (the
/// caller then reports the failure as before). Waits, since the single-flight guard allows one job
/// at a time and several meetings may have been cut off.
pub async fn resume_after_restart<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) -> bool {
    for _ in 0..90 {
        if is_diarization_models_ready() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    if !is_diarization_models_ready() {
        return false;
    }
    for _ in 0..900 {
        if !is_diarization_in_progress() {
            return start_diarization(app.clone(), meeting_id.to_string()).await.is_ok();
        }
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    }
    false
}

/// Set once `ensure_diarization_models` has confirmed both models are present
/// on disk (freshly downloaded or already there). Checked by `api_save_transcript`
/// at meeting-save time so a not-yet-downloaded model can resolve a meeting to
/// `diarization_status = 'unavailable'` immediately instead of spawning a
/// background job that would only fail once it got there.
static DIARIZATION_MODELS_READY: AtomicBool = AtomicBool::new(false);

pub fn is_diarization_models_ready() -> bool {
    DIARIZATION_MODELS_READY.load(Ordering::SeqCst)
}

/// Best-effort proactive download, called from app startup and (redundantly)
/// from recording-start so the multi-minute first-run download isn't sitting
/// on the critical path the first time a meeting actually needs it.
/// `ensure_diarization_models` itself is idempotent (checks `.exists()` first),
/// so calling this repeatedly is cheap once models are already on disk.
pub async fn prefetch_diarization_models<R: Runtime>(app: &AppHandle<R>) {
    match ensure_diarization_models(app, "__prefetch__").await {
        Ok(_) => info!("Diarization models ready (prefetch)"),
        Err(e) => warn!("Diarization model prefetch failed (non-fatal): {}", e),
    }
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

    DIARIZATION_MODELS_READY.store(true, Ordering::SeqCst);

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

/// Runs diarization for a meeting: takes ownership of an already-acquired
/// single-flight guard (held for the entire call so it releases only once
/// this job is fully done), does the work, always emits
/// `diarization-complete`/`diarization-error`, and -- since this is where
/// `diarization_status` actually reaches a terminal value -- dispatches
/// `transcription.completed` for this meeting. Other call sites (the
/// synchronous `unavailable`/guard-collision path, the startup sweep) can
/// also reach a terminal state for the same meeting, so the dispatch itself
/// is deduped -- see `webhooks::dispatcher::dispatch_transcription_completed_webhook`.
pub(crate) async fn run_diarization<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    _guard: DiarizationGuard,
) -> Result<()> {
    if let Some(app_state) = app.try_state::<AppState>() {
        let pool = app_state.db_manager.pool();
        if let Err(e) =
            MeetingsRepository::set_diarization_status(pool, &meeting_id, "running").await
        {
            error!(
                "Failed to set diarization_status = running for meeting {}: {}",
                meeting_id, e
            );
        }
    } else {
        error!(
            "AppState not available; cannot set diarization_status = running for meeting {}",
            meeting_id
        );
    }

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
            if let Some(app_state) = app.try_state::<AppState>() {
                let pool = app_state.db_manager.pool();
                crate::webhooks::dispatcher::dispatch_transcription_completed_webhook(
                    pool,
                    &meeting_id,
                    "completed",
                )
                .await;
            } else {
                error!(
                    "AppState not available; cannot dispatch transcription.completed (completed) for meeting {}",
                    meeting_id
                );
            }
        }
        Err(e) => {
            error!("Diarization failed for meeting {}: {}", meeting_id, e);
            if let Some(app_state) = app.try_state::<AppState>() {
                let pool = app_state.db_manager.pool();
                if let Err(set_err) =
                    MeetingsRepository::set_diarization_status(pool, &meeting_id, "failed").await
                {
                    error!(
                        "Failed to set diarization_status = failed for meeting {}: {}",
                        meeting_id, set_err
                    );
                }
                crate::webhooks::dispatcher::dispatch_transcription_completed_webhook(
                    pool,
                    &meeting_id,
                    "failed",
                )
                .await;
            } else {
                error!(
                    "AppState not available; cannot set diarization_status = failed or dispatch transcription.completed for meeting {}",
                    meeting_id
                );
            }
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

/// Decodes an audio file to mono 16kHz f32 samples ready for VAD or sherpa-onnx,
/// mirroring the two-step decode+resample spawn_blocking pattern the legacy
/// mixed-audio path has always used.
async fn decode_to_16k_samples(path: PathBuf) -> Result<Vec<f32>> {
    let decoded = tokio::task::spawn_blocking(move || decode_audio_file(&path))
        .await
        .map_err(|e| anyhow!("Decode task panicked: {}", e))??;

    tokio::task::spawn_blocking(move || decoded.to_whisper_format())
        .await
        .map_err(|e| anyhow!("Resample task panicked: {}", e))
}

/// VAD-only pass over the mic-only channel of an online-meeting recording: every
/// speech segment is structurally the local user's own voice, so no clustering is
/// needed -- just map each segment to the sentinel `ME_CLUSTER_ID`.
async fn me_segments_from_vad(samples: Vec<f32>) -> Result<Vec<(f32, f32, i32)>> {
    tokio::task::spawn_blocking(move || -> Result<Vec<(f32, f32, i32)>> {
        let speech_segments = vad::get_speech_chunks(&samples, 400)?;
        Ok(speech_segments
            .into_iter()
            .map(|s| {
                (
                    (s.start_timestamp_ms / 1000.0) as f32,
                    (s.end_timestamp_ms / 1000.0) as f32,
                    ME_CLUSTER_ID,
                )
            })
            .collect())
    })
    .await
    .map_err(|e| anyhow!("Me-channel VAD task panicked: {}", e))?
}

/// Collapses clusters from a single diarization run that are almost certainly
/// the same speaker split apart by sherpa-onnx's clustering (e.g. a real
/// speaker's turns separated by a conversational pause landing in two
/// different pyannote clusters). Returns `segments` with merged-away cluster
/// ids rewritten to their canonical cluster's id, and `cluster_embeddings`
/// pruned down to just the surviving canonical clusters.
///
/// Greedy/first-seen: walks clusters in chronological first-appearance order
/// and merges each into the first prior cluster whose embedding is similar
/// enough, rather than maintaining running-average centroids -- keeps this
/// easy to reason about and matches `find_best_voice_match`'s existing
/// single-stored-embedding comparison style. Clusters with no embedding (too
/// little speech to fingerprint) are left as-is: there's no data to justify
/// merging them into anything.
fn merge_similar_clusters(
    segments: Vec<(f32, f32, i32)>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
) -> (Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>) {
    if cluster_embeddings.len() < 2 {
        return (segments, cluster_embeddings);
    }

    let mut cluster_order: Vec<i32> = Vec::new();
    for (_, _, speaker) in &segments {
        if !cluster_order.contains(speaker) {
            cluster_order.push(*speaker);
        }
    }

    let mut canonical: Vec<i32> = Vec::new();
    let mut remap: HashMap<i32, i32> = HashMap::new();
    for cluster in cluster_order {
        let Some(embedding) = cluster_embeddings.get(&cluster) else {
            remap.insert(cluster, cluster);
            continue;
        };

        let best_match = canonical
            .iter()
            .filter_map(|&candidate| {
                cluster_embeddings
                    .get(&candidate)
                    .map(|candidate_embedding| {
                        (
                            candidate,
                            voiceprint::cosine_similarity(embedding, candidate_embedding),
                        )
                    })
            })
            .max_by(|(_, a), (_, b)| a.total_cmp(b));

        match best_match {
            Some((canonical_id, score)) if score >= INTRA_MEETING_MERGE_THRESHOLD => {
                info!(
                    "Merging diarization cluster {} into cluster {} (intra-meeting similarity {:.3})",
                    cluster, canonical_id, score
                );
                remap.insert(cluster, canonical_id);
            }
            _ => {
                canonical.push(cluster);
                remap.insert(cluster, cluster);
            }
        }
    }

    let segments = segments
        .into_iter()
        .map(|(start, end, speaker)| (start, end, *remap.get(&speaker).unwrap_or(&speaker)))
        .collect();

    let merged_embeddings = canonical
        .into_iter()
        .filter_map(|id| cluster_embeddings.get(&id).map(|e| (id, e.clone())))
        .collect();

    (segments, merged_embeddings)
}

/// Folds sliver clusters (see `SLIVER_MAX_SECONDS`) into a real speaker: the
/// most similar one by embedding when the sliver has one, else the one whose
/// speech is nearest in time. Does nothing if no cluster is substantial, so a
/// recording of only short utterances keeps its speakers.
fn absorb_sliver_clusters(
    segments: Vec<(f32, f32, i32)>,
    cluster_embeddings: HashMap<i32, Vec<f32>>,
) -> (Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>) {
    let mut durations: HashMap<i32, f32> = HashMap::new();
    for (start, end, speaker) in &segments {
        *durations.entry(*speaker).or_default() += (end - start).max(0.0);
    }
    if durations.len() < 2 {
        return (segments, cluster_embeddings);
    }
    let total: f32 = durations.values().sum();
    if total <= 0.0 {
        return (segments, cluster_embeddings);
    }
    let is_sliver = |d: f32| d < SLIVER_MAX_SECONDS && d / total < SLIVER_MAX_SHARE;
    let majors: Vec<i32> = durations
        .iter()
        .filter(|(_, d)| !is_sliver(**d))
        .map(|(c, _)| *c)
        .collect();
    if majors.is_empty() {
        return (segments, cluster_embeddings);
    }

    let mut remap: HashMap<i32, i32> = HashMap::new();
    for (&cluster, &d) in &durations {
        if !is_sliver(d) {
            continue;
        }
        let by_embedding = cluster_embeddings.get(&cluster).and_then(|e| {
            majors
                .iter()
                .filter_map(|m| {
                    cluster_embeddings
                        .get(m)
                        .map(|me| (*m, voiceprint::cosine_similarity(e, me)))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(m, _)| m)
        });
        let target = by_embedding.or_else(|| {
            let sliver_start = segments
                .iter()
                .filter(|(_, _, s)| *s == cluster)
                .map(|(start, _, _)| *start)
                .fold(f32::INFINITY, f32::min);
            segments
                .iter()
                .filter(|(_, _, s)| majors.contains(s))
                .min_by(|a, b| {
                    (a.0 - sliver_start)
                        .abs()
                        .total_cmp(&(b.0 - sliver_start).abs())
                })
                .map(|(_, _, s)| *s)
        });
        if let Some(target) = target {
            info!(
                "Absorbing sliver diarization cluster {} ({:.1}s of {:.1}s) into cluster {}",
                cluster, d, total, target
            );
            remap.insert(cluster, target);
        }
    }
    if remap.is_empty() {
        return (segments, cluster_embeddings);
    }

    let segments = segments
        .into_iter()
        .map(|(start, end, speaker)| (start, end, *remap.get(&speaker).unwrap_or(&speaker)))
        .collect();
    let cluster_embeddings = cluster_embeddings
        .into_iter()
        .filter(|(c, _)| !remap.contains_key(c))
        .collect();
    (segments, cluster_embeddings)
}

/// Runs sherpa-onnx offline clustering over `samples`, then computes a
/// per-cluster voice-match embedding and merges same-run clusters that are
/// almost certainly the same speaker (see `merge_similar_clusters`). Shared by
/// the legacy (mixed-audio) and Phase 3 online-mode (system-audio-only)
/// diarization paths.
async fn run_offline_clustering(
    samples: Vec<f32>,
    seg_model_path: &Path,
    embed_model_path: &Path,
    meeting_id: &str,
) -> Result<(Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>)> {
    let seg_model_path_str = seg_model_path.to_string_lossy().into_owned();
    let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();
    let embed_model_path_for_matching = embed_model_path.to_string_lossy().into_owned();
    let meeting_id_owned = meeting_id.to_string();

    tokio::task::spawn_blocking(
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

            // Always computed: used both for cross-meeting voice matching against
            // enrolled speakers, and to merge same-run clusters that are almost
            // certainly one over-segmented speaker (see `merge_similar_clusters`).
            let mut cluster_embeddings: HashMap<i32, Vec<f32>> = HashMap::new();
            if !segments.is_empty() {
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
                            voiceprint::compute_embedding_chunked(&extractor, 16000, &concatenated)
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

            let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
            let (segments, cluster_embeddings) = absorb_sliver_clusters(segments, cluster_embeddings);

            Ok((segments, cluster_embeddings))
        },
    )
    .await
    .map_err(|e| anyhow!("Diarization task panicked: {}", e))?
}

/// Persists one `speaker_embeddings` sample for `speaker_id`. Best-effort: logs and continues on
/// failure, same as the existing matched-cluster reinforcement behavior this was extracted from.
///
/// `activate` recomputes the speaker's averaged voice print, which is what makes a voice
/// recognisable in later meetings (`get_enrolled_speakers` only returns speakers that have one). It
/// is true for a cluster that matched an already-named voice (reinforcing it). It is false for a
/// brand-new, unnamed cluster: the sample is kept only so that naming the voice later can activate
/// it (the audio is gone by then), and the voice is NOT matched against until someone names it.
/// Samples of voices that are never named are purged (`purge_unnamed_samples`).
/// How long a stored sample of a voice nobody named is kept (naming can still activate it).
pub(crate) const UNNAMED_SAMPLE_DAYS: i64 = 30;

async fn persist_cluster_embedding_sample(
    pool: &SqlitePool,
    meeting_id: &str,
    speaker_id: &str,
    cluster_embedding: Option<&Vec<f32>>,
    activate: bool,
) {
    let Some(cluster_embedding) = cluster_embedding else {
        return;
    };

    let sample_id = format!("embedding-{}", Uuid::new_v4());
    let blob = voiceprint::embedding_to_blob(cluster_embedding);
    if let Err(e) = SpeakerEmbeddingsRepository::upsert_sample(
        pool,
        &sample_id,
        speaker_id,
        meeting_id,
        &blob,
        voiceprint::EMBEDDING_MODEL_NAME,
    )
    .await
    {
        warn!(
            "Failed to persist embedding sample for speaker {}: {}",
            speaker_id, e
        );
    }
    if !activate {
        return;
    }
    if let Err(e) = SpeakersRepository::recompute_centroid(pool, speaker_id).await {
        warn!(
            "Failed to recompute centroid for speaker {}: {}",
            speaker_id, e
        );
    }
}

/// Assigns a stable "Speaker N" (or matched-existing-speaker) id to each cluster in
/// `segments`, in first-appearance order (whoever speaks first is "Speaker 1").
///
/// When `persist_new_cluster_embeddings` is set (Phase 3's online-mode system-channel
/// clusters only), a `speaker_embeddings` sample is persisted for *every* cluster --
/// matched or newly created -- during this initial pass, so `voiceprint::enroll_speaker`
/// never needs the (already-deleted-by-then) transient audio file to enroll an
/// online-meeting speaker later. Legacy mode keeps today's behavior: only matched
/// clusters get a reinforcement sample.
async fn label_and_persist_clusters(
    pool: &SqlitePool,
    meeting_id: &str,
    segments: &[(f32, f32, i32)],
    cluster_embeddings: &HashMap<i32, Vec<f32>>,
    enrolled: &[Speaker],
    persist_new_cluster_embeddings: bool,
) -> Result<(Vec<i32>, HashMap<i32, String>)> {
    let mut cluster_order: Vec<i32> = Vec::new();
    for (_, _, speaker) in segments {
        if !cluster_order.contains(speaker) {
            cluster_order.push(*speaker);
        }
    }

    // Pre-resolve which clusters match an already-known speaker. The generic
    // "Speaker N" numbering handed to genuinely new clusters below must skip
    // any name already claimed by a matched/reused speaker in this same run
    // -- otherwise an old enrolled "Speaker 3" being reinforced this run and
    // a brand-new, unrelated cluster can both end up named "Speaker 3".
    let matches: HashMap<i32, (&Speaker, f32)> = cluster_order
        .iter()
        .filter_map(|cluster| {
            let embedding = cluster_embeddings.get(cluster)?;
            let (speaker, score) = find_best_voice_match(embedding, enrolled)?;
            Some((*cluster, (speaker, score)))
        })
        .collect();
    let mut used_names: HashSet<String> = matches
        .values()
        .map(|(speaker, _)| speaker.display_name.clone())
        .collect();

    let mut speaker_ids: HashMap<i32, String> = HashMap::new();
    let mut next_new_speaker_number = 1usize;
    for cluster in &cluster_order {
        let cluster_embedding = cluster_embeddings.get(cluster);

        let speaker_id = if let Some((matched_speaker, score)) = matches.get(cluster) {
            info!(
                "Matched cluster {} in meeting {} to existing speaker {} (score {:.3})",
                cluster, meeting_id, matched_speaker.display_name, score
            );
            // Reinforcement: the comparison embedding was already computed above,
            // so persisting a new sample + recomputing the centroid is nearly free.
            persist_cluster_embedding_sample(pool, meeting_id, &matched_speaker.id, cluster_embedding, true).await;
            matched_speaker.id.clone()
        } else {
            let mut display_name = format!("Speaker {}", next_new_speaker_number);
            while used_names.contains(&display_name) {
                next_new_speaker_number += 1;
                display_name = format!("Speaker {}", next_new_speaker_number);
            }
            next_new_speaker_number += 1;
            used_names.insert(display_name.clone());

            let speaker_id = format!("speaker-{}", Uuid::new_v4());
            SpeakersRepository::create_speaker(pool, &speaker_id, &display_name)
                .await
                .map_err(|e| anyhow!("Failed to create speaker row: {}", e))?;
            if persist_new_cluster_embeddings {
                persist_cluster_embedding_sample(pool, meeting_id, &speaker_id, cluster_embedding, false).await;
            }
            speaker_id
        };

        speaker_ids.insert(*cluster, speaker_id);
    }

    // Voice data stays with voices someone named: clear the prints of unnamed voices and drop their
    // stale samples. Best-effort.
    if let Err(e) = SpeakerEmbeddingsRepository::purge_unnamed(pool, chrono::Duration::days(UNNAMED_SAMPLE_DAYS)).await {
        warn!("Failed to purge the voice data of unnamed speakers: {}", e);
    }

    Ok((cluster_order, speaker_ids))
}

/// Resolves the transient mic-only/system-only WAV paths for `meeting_id`, if this
/// recording was detected as an online meeting (`meeting.platform.is_some()`) and both
/// files are actually present. A failed/missing transient write (disk full, crash,
/// app_data_dir unavailable, etc.) returns `None`, which gracefully falls back to
/// legacy mixed-audio diarization rather than hard-failing.
fn resolve_online_paths<R: Runtime>(
    app: &AppHandle<R>,
    meeting: &crate::database::models::MeetingModel,
    folder_path: &Path,
) -> Option<(PathBuf, PathBuf, PathBuf)> {
    meeting.platform.as_ref()?;
    let app_data_dir = app.path().app_data_dir().ok()?;
    let folder_name = folder_path.file_name()?.to_string_lossy().to_string();
    let dir = transient_sink::transient_dir(&app_data_dir, &folder_name);
    let mic_path = dir.join(transient_sink::MIC_ONLY_FILENAME);
    let sys_path = dir.join(transient_sink::SYS_ONLY_FILENAME);
    if mic_path.exists() && sys_path.exists() {
        Some((dir, mic_path, sys_path))
    } else {
        None
    }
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
        .clone()
        .ok_or_else(|| anyhow!("Meeting {} has no folder_path", meeting_id))?;
    let folder_path = PathBuf::from(folder_path);

    let (seg_model_path, embed_model_path) = ensure_diarization_models(app, meeting_id).await?;

    // Only enrolled (previously-named) speakers are matching candidates; if none
    // exist yet, legacy mode skips the extra embedding pass entirely. Online mode
    // always computes embeddings, since every system-channel cluster (matched or
    // brand new) needs one persisted during this initial pass (see
    // `label_and_persist_clusters`).
    // "Remember voices" off (Settings › Privacy): nothing is matched against old voice prints and no
    // new one is stored, so every voice stays an anonymous "Speaker N" in each meeting.
    let remember = crate::voice_privacy::remember_voices(app);
    let enrolled = if remember {
        SpeakersRepository::get_enrolled_speakers(pool)
            .await
            .map_err(|e| anyhow!("Failed to load enrolled speakers: {}", e))?
    } else {
        Vec::new()
    };

    let online_paths = resolve_online_paths(app, &meeting, &folder_path);

    let (segments, cluster_order, speaker_ids, _transient_guard) = if let Some((dir, mic_path, sys_path)) = online_paths {
        info!(
            "Online-meeting diarization (platform={:?}) for meeting {}: splitting mic/system audio",
            meeting.platform, meeting_id
        );
        // Held for the rest of this function so the transient WAV files are cleaned
        // up on every exit path -- success, an early `?` return below, or panic-unwind.
        let guard = transient_sink::TransientAudioGuard::new(dir);

        emit_progress(app, meeting_id, "decoding", 10, "Decoding mic/system audio...");
        let mic_samples = decode_to_16k_samples(mic_path).await?;
        let sys_samples = decode_to_16k_samples(sys_path).await?;

        emit_progress(app, meeting_id, "diarizing", 30, "Identifying speakers...");

        let me_segments = me_segments_from_vad(mic_samples).await?;
        let (sys_segments, sys_cluster_embeddings) = match run_offline_clustering(
            sys_samples,
            &seg_model_path,
            &embed_model_path,
            meeting_id,
        )
        .await
        {
            Ok(pair) => pair,
            Err(e) => {
                // A silent/near-silent system channel (e.g. a screen-share-only
                // meeting) is a normal, expected "Me-only" outcome, not a failure --
                // only both channels producing nothing is a hard error (checked below).
                warn!(
                    "System-channel diarization produced no result for meeting {} (treated as silence): {}",
                    meeting_id, e
                );
                (Vec::new(), HashMap::new())
            }
        };

        if me_segments.is_empty() && sys_segments.is_empty() {
            return Err(anyhow!(
                "Diarization produced no segments on either channel for meeting {}",
                meeting_id
            ));
        }

        emit_progress(app, meeting_id, "labeling", 70, "Labeling speakers...");

        let (sys_cluster_order, mut speaker_ids) = label_and_persist_clusters(
            pool,
            meeting_id,
            &sys_segments,
            &sys_cluster_embeddings,
            &enrolled,
            remember,
        )
        .await?;

        let mut cluster_order = Vec::new();
        if !me_segments.is_empty() {
            speaker_ids.insert(ME_CLUSTER_ID, ME_SPEAKER_ID.to_string());
            cluster_order.push(ME_CLUSTER_ID);
        }
        cluster_order.extend(sys_cluster_order);

        let mut segments = me_segments;
        segments.extend(sys_segments);

        (segments, cluster_order, speaker_ids, Some(guard))
    } else {
        let audio_path = find_audio_file(&folder_path)?;

        emit_progress(app, meeting_id, "decoding", 10, "Decoding audio file...");
        let samples = decode_to_16k_samples(audio_path).await?;

        info!(
            "Decoded {} samples for diarization on meeting {}",
            samples.len(),
            meeting_id
        );

        emit_progress(app, meeting_id, "diarizing", 30, "Identifying speakers...");

        let (segments, cluster_embeddings) = run_offline_clustering(
            samples,
            &seg_model_path,
            &embed_model_path,
            meeting_id,
        )
        .await?;

        if segments.is_empty() {
            return Err(anyhow!(
                "Diarization produced no segments for meeting {}",
                meeting_id
            ));
        }

        emit_progress(app, meeting_id, "labeling", 70, "Labeling speakers...");

        let (cluster_order, speaker_ids) = label_and_persist_clusters(
            pool,
            meeting_id,
            &segments,
            &cluster_embeddings,
            &enrolled,
            false,
        )
        .await?;

        (segments, cluster_order, speaker_ids, None)
    };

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

    let assigned_count =
        SpeakersRepository::assign_transcript_speakers(pool, meeting_id, &assignments)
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

/// Acquires the single-flight guard atomically before returning, so the
/// caller can tell -- and the DB/webhook layer can react to -- a collision
/// with another meeting's in-progress diarization instead of it being
/// silently dropped forever. The guard is handed to the spawned
/// `run_diarization` call, which holds it for the job's full lifetime.
#[tauri::command]
pub async fn start_diarization<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<(), String> {
    let guard = DiarizationGuard::acquire().map_err(|_| {
        info!(
            "Diarization already in progress, rejecting request for meeting {}",
            meeting_id
        );
        "Diarization already in progress for another meeting".to_string()
    })?;

    tauri::async_runtime::spawn(async move {
        let meeting_id_for_log = meeting_id.clone();
        let app_for_background = app.clone();
        if let Err(e) = run_diarization(app, meeting_id, guard).await {
            error!("Diarization failed for meeting {}: {}", meeting_id_for_log, e);
        }
        crate::recording_session::end_background_work(&app_for_background);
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
    fn test_merge_similar_clusters_merges_above_threshold() {
        // Clusters 0 and 2 are near-identical voices (like the same speaker split
        // across a conversational pause); cluster 1 is clearly a different voice.
        let segments = vec![
            (0.0f32, 5.0f32, 0i32),
            (10.0f32, 15.0f32, 1i32),
            (20.0f32, 25.0f32, 2i32),
        ];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0, 0.0]);
        cluster_embeddings.insert(1, vec![0.0f32, 1.0, 0.0]);
        cluster_embeddings.insert(2, vec![0.9f32, 0.1, 0.0]);

        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);

        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1, 0]);
        assert_eq!(cluster_embeddings.len(), 2);
        assert!(cluster_embeddings.contains_key(&0));
        assert!(cluster_embeddings.contains_key(&1));
    }

    #[test]
    fn test_merge_similar_clusters_leaves_distinct_speakers_alone() {
        let segments = vec![(0.0f32, 5.0f32, 0i32), (10.0f32, 15.0f32, 1i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0]);
        cluster_embeddings.insert(1, vec![0.0f32, 1.0]);

        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);

        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1]);
        assert_eq!(cluster_embeddings.len(), 2);
    }

    #[test]
    fn test_merge_similar_clusters_skips_clusters_without_embeddings() {
        // Cluster 1 has no embedding (too little speech to fingerprint) -- it
        // must survive untouched rather than being merged or dropped.
        let segments = vec![
            (0.0f32, 5.0f32, 0i32),
            (6.0f32, 6.4f32, 1i32),
            (10.0f32, 15.0f32, 2i32),
        ];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(0, vec![1.0f32, 0.0, 0.0]);
        cluster_embeddings.insert(2, vec![0.9f32, 0.1, 0.0]);

        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);

        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(speakers, vec![0, 1, 0]);
        assert_eq!(cluster_embeddings.len(), 1);
        assert!(cluster_embeddings.contains_key(&0));
    }

    #[test]
    fn test_merge_similar_clusters_real_meeting_regression() {
        // Fixture: the two NeMo TitaNet embeddings sherpa-onnx actually produced
        // for meeting-50c132d6 (a solo external speaker whose voice got
        // over-segmented into "Speaker 1" and "Speaker 3" across a pause), pulled
        // from the app's own speaker_embeddings table. Their real cosine
        // similarity is ~0.7146 -- above INTRA_MEETING_MERGE_THRESHOLD (0.6) but
        // below the cross-meeting VOICE_MATCH_THRESHOLD (0.75), which is exactly
        // why they were never being merged before this fix.
        const FIXTURE: &[u8] =
            include_bytes!("testdata/regression_split_speaker_embeddings.bin");
        let speaker_1 = voiceprint::blob_to_embedding(&FIXTURE[..768]).unwrap();
        let speaker_3 = voiceprint::blob_to_embedding(&FIXTURE[768..]).unwrap();
        assert_eq!(speaker_1.len(), 192);
        assert_eq!(speaker_3.len(), 192);

        let similarity = voiceprint::cosine_similarity(&speaker_1, &speaker_3);
        assert!(
            (0.6..0.75).contains(&similarity),
            "fixture similarity {} drifted outside the range this regression test targets",
            similarity
        );

        let segments = vec![(14.61f32, 38.59f32, 1i32), (39.78f32, 47.92f32, 3i32)];
        let mut cluster_embeddings = HashMap::new();
        cluster_embeddings.insert(1, speaker_1);
        cluster_embeddings.insert(3, speaker_3);

        let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);

        let speakers: Vec<i32> = segments.iter().map(|(_, _, s)| *s).collect();
        assert_eq!(
            speakers,
            vec![1, 1],
            "both segments of the single real speaker must collapse onto one cluster id"
        );
        assert_eq!(cluster_embeddings.len(), 1);
    }

    #[test]
    fn test_absorb_sliver_clusters_folds_noise_into_main_speaker() {
        let segments = vec![(0.0, 50.0, 0), (50.0, 51.0, 1), (51.0, 70.0, 0), (70.0, 71.0, 2)];
        let (segs, emb) = absorb_sliver_clusters(segments, HashMap::new());
        assert!(segs.iter().all(|(_, _, s)| *s == 0));
        assert!(emb.is_empty());
    }

    #[test]
    fn test_absorb_sliver_clusters_keeps_real_second_speaker() {
        let segments = vec![(0.0, 30.0, 0), (30.0, 50.0, 1)];
        let (segs, _) = absorb_sliver_clusters(segments, HashMap::new());
        assert!(segs.iter().any(|(_, _, s)| *s == 1));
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

    async fn voice_fixture(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'M', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('sp-new', 'Speaker 1', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')")
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_new_unnamed_cluster_keeps_a_sample_but_gets_no_voice_print() {
        let pool = crate::test_support::test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "m1", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), false).await;

        let (samples,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM speaker_embeddings WHERE speaker_id = 'sp-new'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(samples, 1);
        // No voice print: this voice is not matched against in later meetings until it is named.
        assert!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_cluster_that_matched_a_named_voice_reinforces_its_print() {
        let pool = crate::test_support::test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "m1", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), true).await;
        assert_eq!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn naming_a_voice_activates_the_sample_that_was_kept() {
        let pool = crate::test_support::test_pool().await;
        voice_fixture(&pool).await;
        persist_cluster_embedding_sample(&pool, "m1", "sp-new", Some(&vec![0.5f32, 0.25, 0.125]), false).await;
        assert!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().is_empty());

        assert!(voiceprint::activate_stored_sample(&pool, "sp-new", "m1").await.unwrap());
        assert_eq!(SpeakersRepository::get_enrolled_speakers(&pool).await.unwrap().len(), 1);
        // Nothing stored for another meeting: nothing to activate.
        assert!(!voiceprint::activate_stored_sample(&pool, "sp-new", "m-other").await.unwrap());
    }
}
