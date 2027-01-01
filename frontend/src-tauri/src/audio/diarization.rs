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
// The pure rules (matching a voice, merging over-segmented clusters, assigning lines, naming new
// voices) moved to skjald-core, where the native app shares them.
pub use skjald_core::engines::diarization::{
    absorb_sliver_clusters_capped, assign_speakers_to_transcripts, clustering_num_clusters, find_best_voice_match,
    label_and_persist_clusters, merge_similar_clusters, speaker_cap_from_invitees, INTRA_MEETING_MERGE_THRESHOLD, MAX_SPEAKERS,
};
use skjald_core::engines::speaker_numbers::{device_asked, note_device_run, VoiceStats};
use crate::database::models::Transcript;
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::speaker::{SpeakersRepository, ME_SPEAKER_ID};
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
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Sentinel cluster id for the "Me" (mic-only, VAD-only) segments in an online-meeting
/// diarization run. Never produced by sherpa-onnx's own clustering, which only emits
/// speaker ids `>= 0`.
const ME_CLUSTER_ID: i32 = -1;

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

/// Call audio under this is treated as "no call" for a Record-button meeting.
const MIN_CALL_SPEECH_SECONDS: f32 = 20.0;

/// Seconds of speech on the call channel.
async fn call_speech_seconds(samples: Vec<f32>) -> Result<f32> {
    tokio::task::spawn_blocking(move || -> Result<f32> {
        let chunks = vad::get_speech_chunks(&samples, 400)?;
        Ok(chunks.iter().map(|s| ((s.end_timestamp_ms - s.start_timestamp_ms) / 1000.0) as f32).sum())
    })
    .await
    .map_err(|e| anyhow!("Call-audio VAD task panicked: {}", e))?
}

/// Drops mic segments of which more than half overlaps call speech (the call heard through the speakers).
fn drop_call_echo(me: Vec<(f32, f32, i32)>, call: &[(f32, f32, i32)]) -> Vec<(f32, f32, i32)> {
    me.into_iter()
        .filter(|(start, end, _)| {
            let len = (end - start).max(f32::EPSILON);
            let overlap: f32 = call.iter().map(|(s, e, _)| (end.min(*e) - start.max(*s)).max(0.0)).sum();
            overlap / len <= 0.5
        })
        .collect()
}

/// Segments, one voice embedding per cluster, and how many voices there were before the cap.
type Clustering = (Vec<(f32, f32, i32)>, HashMap<i32, Vec<f32>>, usize);

fn distinct_voices(segments: &[(f32, f32, i32)]) -> usize {
    segments.iter().map(|(_, _, voice)| *voice).collect::<std::collections::HashSet<_>>().len()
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
    num_clusters: i32,
    speaker_cap: Option<usize>,
) -> Result<Clustering> {
    let seg_model_path_str = seg_model_path.to_string_lossy().into_owned();
    let embed_model_path_str = embed_model_path.to_string_lossy().into_owned();
    let embed_model_path_for_matching = embed_model_path.to_string_lossy().into_owned();
    let meeting_id_owned = meeting_id.to_string();

    tokio::task::spawn_blocking(
        move || -> Result<Clustering> {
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
                    num_clusters,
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

            // Numbers for the log at each step (skjald_core::engines::speaker_numbers).
            let found = VoiceStats::of_clusters(&segments, &cluster_embeddings);
            let (segments, cluster_embeddings) = merge_similar_clusters(segments, cluster_embeddings);
            let merged_voices = segments
                .iter()
                .map(|(_, _, voice)| *voice)
                .collect::<std::collections::HashSet<i32>>()
                .len();
            // Noise (a cough, a few mis-clustered syllables) is not a participant: fold slivers into the
            // nearest real speaker, as the native app does.
            let voices_before_cap = distinct_voices(&absorb_sliver_clusters_capped(segments.clone(), cluster_embeddings.clone(), MAX_SPEAKERS).0);
            let (segments, cluster_embeddings) = absorb_sliver_clusters_capped(segments, cluster_embeddings, speaker_cap.unwrap_or(MAX_SPEAKERS));
            let kept = VoiceStats::of_clusters(&segments, &cluster_embeddings);
            note_device_run(device_asked(num_clusters, speaker_cap), &found, merged_voices, &kept);

            Ok((segments, cluster_embeddings, voices_before_cap))
        },
    )
    .await
    .map_err(|e| anyhow!("Diarization task panicked: {}", e))?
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

    // How many voices the person expects. None keeps the old behaviour: the library works it out.
    let num_clusters = clustering_num_clusters(meeting.expected_speaker_count);
    // The online path splits the call on its own and labels the local person "Me" separately, so the
    // call can hold at most one fewer voice than the number chosen for the room.
    let call_num_clusters = if num_clusters > 0 { (num_clusters - 1).max(1) } else { -1 };
    // With no number from the person, the linked calendar event's invitees (plus the person) cap
    // the voices kept. A cap, not a target: the extra least-spoken voices fold into the others.
    let speaker_cap = speaker_cap_from_invitees(
        meeting.expected_speaker_count,
        skjald_core::database::repositories::recording_extras::CalendarEventLink::invitee_count(pool, meeting_id).await,
    );
    let call_speaker_cap = speaker_cap.map(|c| c.saturating_sub(1).max(1));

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

    // A Record-button meeting has no detected platform. Its mic/call split is only trusted when the
    // call side really carried speech; a room meeting (nothing on the system channel) is clustered
    // from the mixed audio as before, because there the mic holds everyone, not just the person.
    let manual = meeting.platform.is_none();
    let mut online_paths = resolve_online_paths(app, &meeting, &folder_path);
    if manual {
        if let Some((dir, mic_path, sys_path)) = online_paths.take() {
            let sys_speech = match decode_to_16k_samples(sys_path.clone()).await {
                Ok(samples) => call_speech_seconds(samples).await.unwrap_or(0.0),
                Err(_) => 0.0,
            };
            if sys_speech >= MIN_CALL_SPEECH_SECONDS {
                online_paths = Some((dir, mic_path, sys_path));
            } else {
                info!("Meeting {meeting_id}: only {sys_speech:.0}s of call audio, clustering the mixed recording instead");
                drop(transient_sink::TransientAudioGuard::new(dir));
            }
        }
    }

    // Voices on the call track before the invitee cap; stays None without such a track.
    let mut call_voices: Option<i64> = None;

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
        let (sys_segments, sys_cluster_embeddings, sys_voices) = match run_offline_clustering(
            sys_samples,
            &seg_model_path,
            &embed_model_path,
            meeting_id,
            call_num_clusters,
            call_speaker_cap,
        )
        .await
        {
            Ok(clustering) => clustering,
            Err(e) => {
                // A silent/near-silent system channel (e.g. a screen-share-only
                // meeting) is a normal, expected "Me-only" outcome, not a failure --
                // only both channels producing nothing is a hard error (checked below).
                warn!(
                    "System-channel diarization produced no result for meeting {} (treated as silence): {}",
                    meeting_id, e
                );
                (Vec::new(), HashMap::new(), 0)
            }
        };
        call_voices = Some(sys_voices as i64);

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

        // Without headphones the call leaks into the mic: a mic segment that is mostly the call's
        // speech is the call, not the person. Only for Record-button meetings.
        let me_segments = if manual { drop_call_echo(me_segments, &sys_segments) } else { me_segments };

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

        let (segments, cluster_embeddings, _) = run_offline_clustering(
            samples,
            &seg_model_path,
            &embed_model_path,
            meeting_id,
            num_clusters,
            speaker_cap,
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

    sqlx::query("UPDATE meetings SET call_voices = ? WHERE id = ?")
        .bind(call_voices)
        .bind(meeting_id)
        .execute(pool)
        .await
        .map_err(|e| anyhow!("Failed to store the call voice count: {}", e))?;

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

/// Runs diarization for `meeting_id` and waits for it. For a caller that needs the speakers in place
/// before it goes on (reprocessing, which writes the outcome next). Err when another job holds the
/// single-flight guard or the job fails.
pub(crate) async fn run_diarization_now<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) -> Result<()> {
    let guard = DiarizationGuard::acquire().map_err(|e| anyhow!(e))?;
    run_diarization(app.clone(), meeting_id.to_string(), guard).await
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

#[cfg(test)]
mod call_echo_tests {
    use super::drop_call_echo;

    #[test]
    fn mic_speech_over_the_call_is_dropped_and_the_rest_kept() {
        let me = vec![(0.0, 4.0, -1), (10.0, 14.0, -1)];
        let call = vec![(0.0, 3.5, 0)];
        assert_eq!(drop_call_echo(me, &call), vec![(10.0, 14.0, -1)]);
    }
}
