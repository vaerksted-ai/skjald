// Audio file import module - allows importing external audio files as new meetings

use crate::api::TranscriptSegment;
use crate::audio::decoder::{decode_audio_file, decode_audio_file_with_progress};
use crate::audio::vad::get_speech_chunks_with_progress;
use crate::config::{DEFAULT_WHISPER_MODEL, DEFAULT_PARAKEET_MODEL};
use crate::parakeet_engine::ParakeetEngine;
use crate::state::AppState;
use crate::whisper_engine::WhisperEngine;
use anyhow::{anyhow, Result};
use log::{debug, error, info, warn};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

use super::audio_processing::create_meeting_folder;
use super::common::{create_scored_transcript_segments, split_segment_at_silence, write_transcripts_json, BatchEngine};
use super::transcription::confidence::{score_key, ScoreMap};
use super::constants::AUDIO_EXTENSIONS;
use super::transcript_import::{is_transcript_extension, parse_transcript, TRANSCRIPT_EXTENSIONS};
use super::recording_preferences::get_default_recordings_folder;

/// Global flag to track if import is in progress
static IMPORT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Global flag to signal cancellation
static IMPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

/// RAII guard for IMPORT_IN_PROGRESS flag
/// Ensures flag is cleared even if import panics or returns early
struct ImportGuard;

impl ImportGuard {
    /// Create guard and set flag atomically
    fn acquire() -> Result<Self, String> {
        if IMPORT_IN_PROGRESS
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("Import already in progress".to_string());
        }
        Ok(ImportGuard)
    }
}

impl Drop for ImportGuard {
    fn drop(&mut self) {
        IMPORT_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

/// VAD redemption time in milliseconds - bridges natural pauses in speech
/// Batch processing needs longer redemption (2000ms) than the live pipeline
/// (500ms) because the entire file is processed at once by VAD with no
/// latency requirement, and short redemption fragments speech at every
/// natural sentence/topic pause (500ms-2s)
const VAD_REDEMPTION_TIME_MS: u32 = 2000;

/// Maximum file size: 20GB (prevents OOM and excessive processing time)
const MAX_FILE_SIZE_BYTES: u64 = 20 * 1024 * 1024 * 1024; // 20GB

/// Information about a selected audio file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFileInfo {
    pub path: String,
    pub filename: String,
    pub duration_seconds: f64,
    pub size_bytes: u64,
    pub format: String,
}

/// Progress update emitted during import
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportProgress {
    pub stage: String, // "copying", "decoding", "vad", "transcribing", "saving"
    pub progress_percentage: u32,
    pub message: String,
}

/// Result of import
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportResult {
    pub meeting_id: String,
    pub title: String,
    pub segments_count: usize,
    pub duration_seconds: f64,
}

/// Error during import
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportError {
    pub error: String,
}

/// Warning emitted during import (non-fatal)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportWarning {
    pub warning: String,
    pub details: Option<String>,
}

/// Response when import is started
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportStarted {
    pub message: String,
}

/// Check if import is currently in progress
pub fn is_import_in_progress() -> bool {
    IMPORT_IN_PROGRESS.load(Ordering::SeqCst)
}

/// Attach an audio file to a meeting that has none (a text-transcript import, or a session
/// whose recording went missing). The transcript is left exactly as it is: nothing is
/// transcribed again, so its lines and corrections stay. With no `source_path` the user is
/// asked to pick the file. Returns `None` if they cancel.
#[tauri::command]
pub async fn attach_recording_command<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
    source_path: Option<String>,
) -> Result<Option<AudioFileInfo>, String> {
    let source_path = match source_path {
        Some(p) => p,
        None => {
            let app_clone = app.clone();
            let picked = tokio::task::spawn_blocking(move || {
                app_clone
                    .dialog()
                    .file()
                    .add_filter("Audio", &AUDIO_EXTENSIONS.iter().copied().collect::<Vec<_>>())
                    .blocking_pick_file()
            })
            .await
            .map_err(|e| format!("File dialog task failed: {}", e))?;
            match picked {
                Some(p) => picked_path(p)?,
                None => return Ok(None),
            }
        }
    };

    attach_recording(&app, &meeting_id, Path::new(&source_path))
        .await
        .map(Some)
        .map_err(|e| {
            error!("Attaching a recording to {} failed: {:#}", meeting_id, e);
            e.to_string()
        })
}

/// The filesystem path of a file the picker returned. On iOS the picker hands back a
/// `file://` URL, which `Path::new` cannot open; `into_path` resolves either form.
fn picked_path(picked: tauri_plugin_dialog::FilePath) -> Result<String, String> {
    picked
        .into_path()
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|e| format!("Could not open the chosen file: {}", e))
}

async fn attach_recording<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    source: &Path,
) -> Result<AudioFileInfo> {
    use crate::database::repositories::meeting::MeetingsRepository;

    let is_transcript = source
        .extension()
        .and_then(|e| e.to_str())
        .map_or(false, is_transcript_extension);
    if is_transcript {
        return Err(anyhow!("That is a text file. Choose an audio or video recording."));
    }

    let src = source.to_path_buf();
    let info = tokio::task::spawn_blocking(move || validate_audio_file(&src))
        .await
        .map_err(|e| anyhow!("Validation task join error: {}", e))??;

    let state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;
    let pool = state.db_manager.pool();
    let meeting = MeetingsRepository::get_meeting_metadata(pool, meeting_id)
        .await
        .map_err(|e| anyhow!("Failed to load the meeting: {}", e))?
        .ok_or_else(|| anyhow!("Meeting not found"))?;

    let existing = meeting
        .folder_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|f| f.is_dir());
    let folder = match existing {
        Some(folder) => {
            if super::retranscription::find_audio_file(&folder).is_ok() {
                return Err(anyhow!("This meeting already has a recording"));
            }
            folder
        }
        None => {
            let app_data_dir = app.path().app_data_dir().ok();
            let base = get_default_recordings_folder(app_data_dir.as_deref());
            let folder = create_meeting_folder(&base, &meeting.title, false)?;
            sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
                .bind(folder.to_string_lossy().to_string())
                .bind(meeting_id)
                .execute(pool)
                .await
                .map_err(|e| anyhow!("Failed to save the meeting folder: {}", e))?;
            folder
        }
    };

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_else(|| "mp4".to_string());
    let dest_name = format!("audio.{}", ext);
    let dest = folder.join(&dest_name);
    let temp = folder.join(format!(".{}.tmp", dest_name));

    let (from, to_temp, to_dest) = (source.to_path_buf(), temp.clone(), dest.clone());
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::copy(&from, &to_temp)?;
        std::fs::rename(&to_temp, &to_dest)
    })
    .await
    .map_err(|e| anyhow!("Copy task join error: {}", e))?
    .map_err(|e| anyhow!("Failed to copy the recording: {}", e))?;

    if let Err(e) = record_audio_in_metadata(&folder, &dest_name, info.duration_seconds) {
        warn!("Failed to update metadata.json: {}", e);
    }

    info!("Attached {} to meeting {}", dest.display(), meeting_id);
    let _ = app.emit(
        "recording-attached",
        serde_json::json!({ "meetingId": meeting_id, "duration_seconds": info.duration_seconds }),
    );
    Ok(info)
}

/// Point metadata.json at the attached file, keeping whatever else it holds.
fn record_audio_in_metadata(folder: &Path, audio_filename: &str, duration_seconds: f64) -> Result<()> {
    let path = folder.join("metadata.json");
    let temp = folder.join(".metadata.json.tmp");
    let mut json: serde_json::Value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({ "version": "1.0", "status": "completed" }));
    if let Some(obj) = json.as_object_mut() {
        obj.insert("audio_file".into(), serde_json::json!(audio_filename));
        let has_duration = obj.get("duration_seconds").and_then(|d| d.as_f64()).map_or(false, |d| d > 0.0);
        if !has_duration {
            obj.insert("duration_seconds".into(), serde_json::json!(duration_seconds));
        }
    }
    std::fs::write(&temp, serde_json::to_string_pretty(&json)?)?;
    std::fs::rename(&temp, &path)?;
    Ok(())
}

/// Cancel ongoing import
pub fn cancel_import() {
    IMPORT_CANCELLED.store(true, Ordering::SeqCst);
}

/// Validate an audio file and return its info using metadata-only approach
/// Falls back to full decode if metadata is unavailable
pub fn validate_audio_file(path: &Path) -> Result<AudioFileInfo> {
    // Check file exists
    if !path.exists() {
        return Err(anyhow!("File does not exist: {}", path.display()));
    }

    // Check extension
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    let is_transcript = is_transcript_extension(&extension);
    if !is_transcript && !AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        return Err(anyhow!(
            "Unsupported format: .{}. Supported: {}, {}",
            extension,
            AUDIO_EXTENSIONS.join(", "),
            TRANSCRIPT_EXTENSIONS.join(", ")
        ));
    }

    // Get file size
    let metadata = std::fs::metadata(path)
        .map_err(|e| anyhow!("Cannot read file: {}", e))?;
    let size_bytes = metadata.len();

    if size_bytes == 0 {
        return Err(anyhow!(
            "The file is empty (0 bytes). If it lives in iCloud or another cloud folder, wait for it to finish downloading and try again."
        ));
    }

    // Check file size limit
    if size_bytes > MAX_FILE_SIZE_BYTES {
        return Err(anyhow!(
            "File too large: {:.2}GB. Maximum supported size is {}GB",
            size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            MAX_FILE_SIZE_BYTES / (1024 * 1024 * 1024)
        ));
    }

    // Get filename without extension for title
    let filename = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Audio")
        .to_string();

    // A text transcript: parse it now so a bad file fails here, and report its span.
    if is_transcript {
        let bytes = std::fs::read(path).map_err(|e| anyhow!("Cannot read file: {}", e))?;
        let parsed = parse_transcript(&bytes)?;
        return Ok(AudioFileInfo {
            path: path.to_string_lossy().to_string(),
            filename,
            duration_seconds: parsed.duration_seconds(),
            size_bytes,
            format: extension.to_uppercase(),
        });
    }

    // Try fast metadata-only validation first
    let duration_seconds = match extract_duration_from_metadata(path) {
        Ok(duration) => {
            debug!(
                "Got duration from metadata: {:.2}s (fast path)",
                duration
            );
            duration
        }
        Err(e) => {
            // Fallback to full decode if metadata unavailable
            warn!(
                "Metadata extraction failed: {}, falling back to full decode",
                e
            );
            let decoded = decode_audio_file(path)?;
            decoded.duration_seconds
        }
    };

    Ok(AudioFileInfo {
        path: path.to_string_lossy().to_string(),
        filename,
        duration_seconds,
        size_bytes,
        format: extension.to_uppercase(),
    })
}

/// Turn a symphonia probe failure into something a person can act on.
fn probe_error(e: symphonia::core::errors::Error) -> anyhow::Error {
    use symphonia::core::errors::Error;
    match &e {
        Error::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof => anyhow!(
            "The audio file is incomplete or damaged (it ends before its header could be read). Re-export or re-download it and try again."
        ),
        Error::Unsupported(_) => anyhow!("This audio format is not recognised: {}", e),
        _ => anyhow!("Failed to probe audio format: {}", e),
    }
}

/// Extract duration from audio file metadata without full decode
/// Returns error if metadata is unavailable, triggering fallback to full decode
fn extract_duration_from_metadata(path: &Path) -> Result<f64> {
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    // Open the file
    let source = super::decoder::open_media_source(path)?;

    let mss = MediaSourceStream::new(source, Default::default());

    // Set up format hint based on file extension
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    // Probe the file format (lightweight operation)
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(probe_error)?;

    let format = probed.format;

    // Find the first audio track
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No audio track found in file"))?;

    // Extract duration from metadata
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| anyhow!("Unknown sample rate"))?;

    let n_frames = track
        .codec_params
        .n_frames
        .ok_or_else(|| anyhow!("Frame count not available in metadata"))?;

    let duration_seconds = n_frames as f64 / sample_rate as f64;

    debug!(
        "Extracted metadata: {}Hz, {} frames, {:.2}s",
        sample_rate, n_frames, duration_seconds
    );

    Ok(duration_seconds)
}

/// Where an import came from, when it is not the Import page: written with the meeting, in the
/// same transaction, so a session can never exist without its origin.
#[derive(Debug, Clone)]
pub struct ImportOrigin {
    /// `meetings.source`.
    pub source: &'static str,
    /// The Apple Watch's id for the recording (`meetings.watch_id`, unique).
    pub watch_id: Option<String>,
}

/// Start import of an audio file
pub async fn start_import<R: Runtime>(
    app: AppHandle<R>,
    source_path: String,
    title: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    origin: Option<ImportOrigin>,
) -> Result<ImportResult> {
    // Acquire guard - ensures flag is cleared even on panic/early return
    let _guard = ImportGuard::acquire().map_err(|e| anyhow!(e))?;

    // Reset cancellation flag
    IMPORT_CANCELLED.store(false, Ordering::SeqCst);

    let batch_engine = BatchEngine::from_provider(provider.as_deref());
    let result = run_import(
        app.clone(),
        source_path,
        title,
        language,
        model,
        provider,
        created_at,
        origin,
    )
    .await;

    // Unload the engine after the batch job (success, failure, or cancellation)
    super::common::unload_engine_after_batch(batch_engine).await;

    // Guard will automatically clear flag on drop
    // No need for manual: IMPORT_IN_PROGRESS.store(false, Ordering::SeqCst);

    match &result {
        Ok(res) => {
            let _ = app.emit(
                "import-complete",
                serde_json::json!({
                    "meeting_id": res.meeting_id,
                    "title": res.title,
                    "segments_count": res.segments_count,
                    "duration_seconds": res.duration_seconds
                }),
            );
        }
        Err(e) => {
            error!("Import failed: {:#}", e);
            let _ = app.emit(
                "import-error",
                ImportError {
                    error: e.to_string(),
                },
            );
        }
    }

    result
}

/// Transcribes the copied audio on this device: decode, VAD, then Whisper or Parakeet.
/// Returns the lines as `(text, start_ms, end_ms)`, how sure the engine was of each, and the
/// audio's length in seconds. Removes `meeting_folder` itself when the import is cancelled.
async fn transcribe_locally<R: Runtime>(
    app: &AppHandle<R>,
    dest_path: &Path,
    meeting_folder: &Path,
    language: Option<String>,
    model: Option<String>,
    batch_engine: BatchEngine,
) -> Result<(Vec<(String, f64, f64)>, ScoreMap, f64)> {
    let app = app.clone();
    let dest_path = dest_path.to_path_buf();
    emit_progress(&app, "decoding", 15, "Decoding audio file...");

    // Decode the audio file with progress updates
    let app_for_decode = app.clone();
    let decode_progress = Box::new(move |progress: u32, msg: &str| {
        // Map decode progress: 15% + (progress * 0.05) to go from 15% to 20%
        let overall_progress = 15 + ((progress as f32 * 0.05) as u32);
        emit_progress(&app_for_decode, "decoding", overall_progress, msg);
    });

    let path_for_decode = dest_path.clone();
    let decoded = tokio::task::spawn_blocking(move || {
        decode_audio_file_with_progress(&path_for_decode, Some(decode_progress))
    })
    .await
    .map_err(|e| anyhow!("Decode task join error: {}", e))??;
    let duration_seconds = decoded.duration_seconds;

    info!(
        "Decoded audio: {:.2}s, {}Hz, {} channels",
        duration_seconds, decoded.sample_rate, decoded.channels
    );

    emit_progress(&app, "resampling", 20, "Converting audio format...");

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&meeting_folder);
        return Err(anyhow!("Import cancelled"));
    }

    // Convert to 16kHz mono format with progress updates
    let app_for_resample = app.clone();
    let resample_progress = Box::new(move |progress: u32, msg: &str| {
        // Map resample progress: 20% + (progress * 0.05) to go from 20% to 25%
        let overall_progress = 20 + ((progress as f32 * 0.05) as u32);
        emit_progress(&app_for_resample, "resampling", overall_progress, msg);
    });

    let audio_samples = tokio::task::spawn_blocking(move || {
        decoded.to_whisper_format_with_progress(Some(resample_progress))
    })
    .await
    .map_err(|e| anyhow!("Resample task join error: {}", e))?;
    info!(
        "Converted to 16kHz mono format: {} samples",
        audio_samples.len()
    );

    emit_progress(&app, "vad", 25, "Detecting speech segments...");

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&meeting_folder);
        return Err(anyhow!("Import cancelled"));
    }

    // Use VAD to find speech segments
    let app_for_vad = app.clone();

    let speech_segments = tokio::task::spawn_blocking(move || {
        get_speech_chunks_with_progress(
            &audio_samples,
            VAD_REDEMPTION_TIME_MS,
            |vad_progress, segments_found| {
                let overall_progress = 25 + (vad_progress as f32 * 0.05) as u32;
                emit_progress(
                    &app_for_vad,
                    "vad",
                    overall_progress,
                    &format!(
                        "Detecting speech segments... {}% ({} found)",
                        vad_progress, segments_found
                    ),
                );
                !IMPORT_CANCELLED.load(Ordering::SeqCst)
            },
        )
    })
    .await
    .map_err(|e| anyhow!("VAD task panicked: {}", e))?
    .map_err(|e| anyhow!("VAD processing failed: {}", e))?;

    let total_segments = speech_segments.len();
    info!("VAD detected {} speech segments (redemption_time={}ms)", total_segments, VAD_REDEMPTION_TIME_MS);

    // Diagnostic: log segment duration distribution
    if !speech_segments.is_empty() {
        let durations_ms: Vec<f64> = speech_segments.iter()
            .map(|s| s.end_timestamp_ms - s.start_timestamp_ms)
            .collect();
        let total_speech_ms: f64 = durations_ms.iter().sum();
        let avg_duration = total_speech_ms / durations_ms.len() as f64;
        let min_duration = durations_ms.iter().cloned().fold(f64::INFINITY, f64::min);
        let max_duration = durations_ms.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        info!(
            "VAD segment stats: avg={:.0}ms, min={:.0}ms, max={:.0}ms, total_speech={:.1}s/{:.1}s ({:.0}%)",
            avg_duration, min_duration, max_duration,
            total_speech_ms / 1000.0, duration_seconds,
            (total_speech_ms / 1000.0 / duration_seconds) * 100.0
        );
        // Log first 10 segments for detailed inspection
        for (i, seg) in speech_segments.iter().take(10).enumerate() {
            let dur = seg.end_timestamp_ms - seg.start_timestamp_ms;
            debug!("  Segment {}: {:.0}ms-{:.0}ms ({:.0}ms, {} samples)",
                i, seg.start_timestamp_ms, seg.end_timestamp_ms, dur, seg.samples.len());
        }
        if total_segments > 10 {
            debug!("  ... and {} more segments", total_segments - 10);
        }
    }

    if total_segments == 0 {
        warn!("No speech detected in audio");

        // Emit warning to frontend
        let _ = app.emit(
            "import-warning",
            ImportWarning {
                warning: "No speech detected in audio file".to_string(),
                details: Some(
                    "The file was imported successfully, but VAD did not detect any speech. \
                     The meeting was created but contains no transcripts.".to_string()
                ),
            },
        );
        // Still create the meeting, just with no transcripts
    }

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&meeting_folder);
        return Err(anyhow!("Import cancelled"));
    }

    emit_progress(&app, "transcribing", 30, "Loading transcription engine...");

    // Initialize the appropriate engine
    let whisper_engine = if batch_engine == BatchEngine::Whisper && total_segments > 0 {
        Some(get_or_init_whisper(&app, model.as_deref()).await?)
    } else {
        None
    };
    let parakeet_engine = if batch_engine == BatchEngine::Parakeet && total_segments > 0 {
        Some(get_or_init_parakeet(&app, model.as_deref()).await?)
    } else {
        None
    };
    let hviske_engine = if batch_engine == BatchEngine::Hviske && total_segments > 0 {
        Some(crate::hviske_engine::engine_for_batch(&app, model.as_deref()).await?)
    } else {
        None
    };

    // Split very long segments at silence boundaries for better transcription quality.
    // Hard cuts at arbitrary sample positions lose words at boundaries. Instead, scan
    // for the lowest-energy window near the target split point and cut there.
    const MAX_SEGMENT_SAMPLES: usize = 25 * 16000; // 25 seconds at 16kHz

    let mut processable_segments: Vec<crate::audio::vad::SpeechSegment> = Vec::new();
    for segment in &speech_segments {
        if segment.samples.len() > MAX_SEGMENT_SAMPLES {
            debug!(
                "Splitting large segment ({:.0}ms, {} samples) at silence boundaries",
                segment.end_timestamp_ms - segment.start_timestamp_ms,
                segment.samples.len()
            );

            let sub_segments = split_segment_at_silence(segment, MAX_SEGMENT_SAMPLES);
            debug!("Split into {} sub-segments", sub_segments.len());
            processable_segments.extend(sub_segments);
        } else {
            processable_segments.push(segment.clone());
        }
    }

    let processable_count = processable_segments.len();
    info!("Processing {} segments (after splitting)", processable_count);

    // Process each speech segment
    let mut all_transcripts: Vec<(String, f64, f64)> = Vec::new();
    let mut scores = ScoreMap::new();
    let mut total_confidence = 0.0f32;
    let mut scored_count = 0usize;

    for (i, segment) in processable_segments.iter().enumerate() {
        if IMPORT_CANCELLED.load(Ordering::SeqCst) {
            let _ = std::fs::remove_dir_all(&meeting_folder);
            return Err(anyhow!("Import cancelled"));
        }

        let progress = 30 + ((i as f32 / processable_count.max(1) as f32) * 50.0) as u32;
        let segment_duration_sec = (segment.end_timestamp_ms - segment.start_timestamp_ms) / 1000.0;
        emit_progress(
            &app,
            "transcribing",
            progress,
            &format!(
                "Transcribing segment {} of {} ({:.1}s)...",
                i + 1,
                processable_count,
                segment_duration_sec
            ),
        );

        // Skip very short segments
        if segment.samples.len() < 1600 {
            debug!(
                "Skipping short segment {} with {} samples",
                i,
                segment.samples.len()
            );
            continue;
        }

        // Transcribe
        let (text, line_confidence) = if batch_engine == BatchEngine::Hviske {
            // Danish only: the language argument cannot change that. No confidence scores.
            let engine = hviske_engine.as_ref().unwrap();
            let text = engine
                .transcribe(segment.samples.clone(), "da")
                .await
                .map_err(|e| anyhow!("hviske transcription failed on segment {}: {}", i, e))?;
            (text, None)
        } else if batch_engine == BatchEngine::Parakeet {
            let engine = parakeet_engine.as_ref().unwrap();
            engine
                .transcribe_audio_scored(segment.samples.clone())
                .await
                .map_err(|e| anyhow!("Parakeet transcription failed on segment {}: {}", i, e))?
        } else {
            let engine = whisper_engine.as_ref().unwrap();
            // iOS refuses GPU work to a backgrounded app: wait for the app to come back
            // rather than fail the import (the Watch path retries on a timer and would
            // spend its attempts), and retry a segment the GPU refused once it is back.
            let defer = cfg!(target_os = "ios") && crate::whisper_engine::whisper_gpu_usable();
            if defer {
                crate::foreground::wait_for_foreground_named(&IMPORT_CANCELLED, None, "Import transcription").await;
            }
            let epoch = crate::notifications::outcome_ready::foreground_epoch();
            let mut attempt = engine
                .transcribe_audio_scored(segment.samples.clone(), language.clone(), None)
                .await;
            if let Err(e) = &attempt {
                if defer && crate::foreground::is_gpu_refusal(&e.to_string()) {
                    crate::foreground::wait_for_foreground_named(&IMPORT_CANCELLED, Some(epoch), "Import transcription").await;
                    attempt = engine
                        .transcribe_audio_scored(segment.samples.clone(), language.clone(), None)
                        .await;
                }
            }
            let scored = attempt.map_err(|e| anyhow!("Whisper transcription failed on segment {}: {}", i, e))?;
            (scored.text, scored.confidence)
        };

        let trimmed = text.trim();
        if !trimmed.is_empty() {
            debug!(
                "Segment {}/{}: {:.1}s, conf={}, text='{}'",
                i + 1, processable_count, segment_duration_sec,
                line_confidence.as_ref().map_or("N/A".to_string(), |c| format!("{:.2}", c.confidence)),
                if trimmed.len() > 80 { let mut end = 80; while !trimmed.is_char_boundary(end) { end -= 1; } &trimmed[..end] } else { trimmed }
            );
            if let Some(known) = line_confidence {
                total_confidence += known.confidence;
                scored_count += 1;
                scores.insert(score_key(segment.start_timestamp_ms), known);
            }
            all_transcripts.push((text, segment.start_timestamp_ms, segment.end_timestamp_ms));
        } else {
            debug!("Segment {}/{}: {:.1}s — empty transcription", i + 1, processable_count, segment_duration_sec);
        }
    }

    let transcribed_count = all_transcripts.len();
    let avg_confidence = if scored_count > 0 {
        format!("{:.2}", total_confidence / scored_count as f32)
    } else {
        "N/A".to_string()
    };

    info!(
        "Transcription complete: {} segments transcribed out of {}, avg confidence: {}",
        transcribed_count, processable_count, avg_confidence
    );

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&meeting_folder);
        return Err(anyhow!("Import cancelled"));
    }

    Ok((all_transcripts, scores, duration_seconds))
}

/// Internal function to run import
async fn run_import<R: Runtime>(
    app: AppHandle<R>,
    source_path: String,
    title: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    origin: Option<ImportOrigin>,
) -> Result<ImportResult> {
    let _awake = crate::recording_session::KeepAwake::new(&app);
    let source = PathBuf::from(&source_path);

    // Validate source file
    if !source.exists() {
        return Err(anyhow!("Source file not found: {}", source.display()));
    }

    if source
        .extension()
        .and_then(|e| e.to_str())
        .map_or(false, is_transcript_extension)
    {
        return run_transcript_import(app, source, title, created_at).await;
    }

    info!(
        "Starting import for '{}' from {} with language {:?}, model {:?}, provider {:?}",
        title, source_path, language, model, provider
    );

    // Determine which provider to use (default to whisper)
    let batch_engine = BatchEngine::from_provider(provider.as_deref());

    emit_progress(&app, "copying", 5, "Creating meeting folder...");

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Import cancelled"));
    }

    // Create meeting folder
    let app_data_dir = app.path().app_data_dir().ok();
    let base_folder = get_default_recordings_folder(app_data_dir.as_deref());
    let meeting_folder = create_meeting_folder(&base_folder, &title, false)?;

    // Copy audio file to meeting folder
    emit_progress(&app, "copying", 10, "Copying audio file...");

    let dest_filename = format!(
        "audio.{}",
        source
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4")
    );
    let dest_path = meeting_folder.join(&dest_filename);

    let src = source.clone();
    let dst = dest_path.clone();
    tokio::task::spawn_blocking(move || std::fs::copy(&src, &dst))
        .await
        .map_err(|e| anyhow!("Copy task join error: {}", e))?
        .map_err(|e| anyhow!("Failed to copy audio file: {}", e))?;

    info!("Copied audio to: {}", dest_path.display());

    // Check for cancellation
    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        // Cleanup: remove the meeting folder
        let _ = std::fs::remove_dir_all(&meeting_folder);
        return Err(anyhow!("Import cancelled"));
    }

    // Cloud (when chosen and connected) replaces decode, VAD and transcription, and also
    // brings the outcome; the meeting is then created exactly as for a local transcription.
    let mut cloud_outcome: Option<serde_json::Value> = None;
    let mut cloud_speakers: Option<(Vec<super::cloud_speakers::SpeakerLine>, Vec<crate::cloud_processing::CloudSpeaker>)> = None;
    let cloud = match app.try_state::<AppState>() {
        Some(state) => crate::cloud_run::processor_if_cloud(state.db_manager.pool()).await,
        None => None,
    };
    let (all_transcripts, scores, duration_seconds) = match cloud {
        Some(processor) => {
            emit_progress(&app, "transcribing", 30, "Sending the audio to Skjald Cloud...");
            let app_for_progress = app.clone();
            let input = crate::record_flow::cloud_process::JobInput {
                audio_path: &dest_path,
                language: language.as_deref().filter(|l| !l.is_empty() && *l != "auto" && *l != "auto-translate"),
                watch: origin.as_ref().map_or(false, |o| o.source == "watch"),
                summary_language: None,
                vocabulary: Vec::new(),
                markers_ms: Vec::new(),
                speaker_count: None,
                attendees: Vec::new(),
            };
            let out = crate::record_flow::cloud_process::run_job(
                &processor,
                &input,
                None,
                std::sync::Arc::new(|| IMPORT_CANCELLED.load(Ordering::SeqCst)),
                std::time::Duration::from_secs(3),
                move |done, total| {
                    let pct = if total > 0.0 { 30 + ((done / total).min(1.0) * 50.0) as u32 } else { 30 };
                    emit_progress(&app_for_progress, "transcribing", pct, "Skjald Cloud is writing it up...");
                },
            )
            .await;
            let out = match out {
                Ok(o) => o,
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&meeting_folder);
                    return Err(anyhow!("{e}"));
                }
            };
            cloud_outcome = Some(out.outcome);
            cloud_speakers = Some((out.speaker_lines, out.speakers));
            (out.lines, ScoreMap::new(), out.duration_seconds)
        }
        None => transcribe_locally(&app, &dest_path, &meeting_folder, language, model, batch_engine).await?,
    };

    emit_progress(&app, "saving", 85, "Creating meeting...");

    // Create transcript segments
    let segments = create_scored_transcript_segments(&all_transcripts, &scores);

    // Save to database
    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;

    let meeting_id = create_meeting_with_transcripts(
        app_state.db_manager.pool(),
        &title,
        &segments,
        meeting_folder.to_string_lossy().to_string(),
        created_at,
        origin.as_ref(),
    )
    .await?;

    // Write transcripts.json and metadata.json to the meeting folder
    emit_progress(&app, "saving", 90, "Writing transcript files...");

    if let Err(e) = write_transcripts_json(&meeting_folder, &segments) {
        warn!("Failed to write transcripts.json: {}", e);
    }

    if let Err(e) = write_import_metadata(
        &meeting_folder,
        &meeting_id,
        &title,
        duration_seconds,
        Some(&dest_filename),
        "import",
        created_at,
    ) {
        warn!("Failed to write metadata.json: {}", e);
    }

    crate::meeting_markdown::regenerate_meeting_markdown(app_state.db_manager.pool(), &meeting_id)
        .await;

    // The cloud's voices, matched with the voice prints on this device (never uploaded).
    if let Some((lines, speakers)) = &cloud_speakers {
        let remember = crate::voice_privacy::remember_voices(&app);
        if let Err(e) = super::cloud_speakers::apply(app_state.db_manager.pool(), remember, &meeting_id, lines, speakers).await {
            warn!("Could not store the cloud speakers for {}: {}", meeting_id, e);
        }
    }

    if let Some(outcome) = &cloud_outcome {
        // A failed outcome does not fail the import: the transcript is saved and the outcome
        // can be written again from the meeting.
        if let Err(e) = crate::cloud_run::store_outcome(&app, app_state.db_manager.pool(), &meeting_id, outcome).await {
            warn!("Could not store the cloud outcome for {}: {}", meeting_id, e);
        }
    }

    emit_progress(&app, "complete", 100, "Import complete");

    Ok(ImportResult {
        meeting_id,
        title,
        segments_count: segments.len(),
        duration_seconds,
    })
}

/// Import a text transcript (SRT, VTT, TXT) as a new meeting. No audio is involved:
/// nothing is transcribed and the meeting has no recording until one is attached.
async fn run_transcript_import<R: Runtime>(
    app: AppHandle<R>,
    source: PathBuf,
    title: String,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<ImportResult> {
    use crate::database::repositories::speaker::SpeakersRepository;
    use std::collections::HashMap;

    emit_progress(&app, "copying", 10, "Reading the transcript...");

    let src = source.clone();
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(&src))
        .await
        .map_err(|e| anyhow!("Read task join error: {}", e))?
        .map_err(|e| anyhow!("Failed to read transcript: {}", e))?;
    let parsed = parse_transcript(&bytes)?;
    let duration_seconds = parsed.duration_seconds();

    info!(
        "Parsed transcript: {} lines, {:.0}s, timings {}",
        parsed.lines.len(),
        duration_seconds,
        if parsed.timed { "from the file" } else { "estimated" }
    );

    if IMPORT_CANCELLED.load(Ordering::SeqCst) {
        return Err(anyhow!("Import cancelled"));
    }

    let app_data_dir = app.path().app_data_dir().ok();
    let base_folder = get_default_recordings_folder(app_data_dir.as_deref());
    let meeting_folder = create_meeting_folder(&base_folder, &title, false)?;

    // Keep the original next to the parsed copy. "source.<ext>" is not an audio extension,
    // so `find_audio_file` never mistakes it for a recording.
    let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("txt").to_lowercase();
    if let Err(e) = std::fs::write(meeting_folder.join(format!("source.{}", ext)), &bytes) {
        warn!("Failed to keep the original transcript file: {}", e);
    }

    emit_progress(&app, "saving", 60, "Creating meeting...");

    let tuples: Vec<(String, f64, f64)> = parsed
        .lines
        .iter()
        .map(|l| (l.text.clone(), l.start_seconds * 1000.0, l.end_seconds * 1000.0))
        .collect();
    let segments = super::common::create_transcript_segments(&tuples);

    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;
    let pool = app_state.db_manager.pool();

    let meeting_id = create_meeting_with_transcripts(
        pool,
        &title,
        &segments,
        meeting_folder.to_string_lossy().to_string(),
        created_at,
        None,
    )
    .await?;

    // Speaker labels from the file, one speaker per distinct name.
    let mut speaker_ids: HashMap<String, String> = HashMap::new();
    let mut assignments: Vec<(String, String)> = Vec::new();
    for (segment, line) in segments.iter().zip(&parsed.lines) {
        let Some(name) = &line.speaker else { continue };
        let id = match speaker_ids.get(name) {
            Some(id) => id.clone(),
            None => {
                let id = format!("speaker-{}", Uuid::new_v4());
                SpeakersRepository::create_speaker(pool, &id, name)
                    .await
                    .map_err(|e| anyhow!("Failed to create speaker '{}': {}", name, e))?;
                speaker_ids.insert(name.clone(), id.clone());
                id
            }
        };
        assignments.push((segment.id.clone(), id));
    }
    if !assignments.is_empty() {
        SpeakersRepository::assign_transcript_speakers(pool, &meeting_id, &assignments)
            .await
            .map_err(|e| anyhow!("Failed to assign speakers: {}", e))?;
    }

    emit_progress(&app, "saving", 90, "Writing transcript files...");
    if let Err(e) = write_transcripts_json(&meeting_folder, &segments) {
        warn!("Failed to write transcripts.json: {}", e);
    }
    if let Err(e) = write_import_metadata(
        &meeting_folder,
        &meeting_id,
        &title,
        duration_seconds,
        None,
        "import",
        created_at,
    ) {
        warn!("Failed to write metadata.json: {}", e);
    }

    crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;

    emit_progress(&app, "complete", 100, "Import complete");

    Ok(ImportResult {
        meeting_id,
        title,
        segments_count: segments.len(),
        duration_seconds,
    })
}

/// The date a session took place, from the import page: a full RFC 3339 instant, or a
/// plain `YYYY-MM-DD` (taken as noon in the local time zone, so the day never slips
/// across midnight when shown in another zone).
pub fn parse_meeting_date(raw: Option<&str>) -> Result<Option<chrono::DateTime<chrono::Utc>>> {
    use chrono::TimeZone;
    let Some(raw) = raw.map(str::trim).filter(|r| !r.is_empty()) else {
        return Ok(None);
    };
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Ok(Some(dt.with_timezone(&chrono::Utc)));
    }
    let date = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
        .map_err(|_| anyhow!("'{}' is not a date (expected YYYY-MM-DD)", raw))?;
    let noon = date.and_hms_opt(12, 0, 0).unwrap();
    let local = chrono::Local
        .from_local_datetime(&noon)
        .earliest()
        .ok_or_else(|| anyhow!("'{}' is not a valid local date", raw))?;
    Ok(Some(local.with_timezone(&chrono::Utc)))
}

/// Emit progress event
fn emit_progress<R: Runtime>(app: &AppHandle<R>, stage: &str, progress: u32, message: &str) {
    let _ = app.emit(
        "import-progress",
        ImportProgress {
            stage: stage.to_string(),
            progress_percentage: progress,
            message: message.to_string(),
        },
    );
}


/// Create a new meeting with transcripts in the database
async fn create_meeting_with_transcripts(
    pool: &sqlx::SqlitePool,
    title: &str,
    segments: &[TranscriptSegment],
    folder_path: String,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    origin: Option<&ImportOrigin>,
) -> Result<String> {
    let meeting_id = format!("meeting-{}", Uuid::new_v4());
    let now = chrono::Utc::now();
    // The date the meeting actually happened on, when the user set one.
    let created = created_at.unwrap_or(now);

    // Start transaction
    let mut conn = pool.acquire().await.map_err(|e| anyhow!("DB error: {}", e))?;
    let mut tx = sqlx::Connection::begin(&mut *conn)
        .await
        .map_err(|e| anyhow!("Failed to start transaction: {}", e))?;

    // Insert meeting
    sqlx::query(
        "INSERT INTO meetings (id, title, created_at, updated_at, folder_path, source, watch_id)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&meeting_id)
    .bind(title)
    .bind(created)
    .bind(now)
    .bind(&folder_path)
    .bind(origin.map(|o| o.source).unwrap_or("import"))
    .bind(origin.and_then(|o| o.watch_id.as_deref()))
    .execute(&mut *tx)
    .await
    .map_err(|e| anyhow!("Failed to create meeting: {}", e))?;

    // Insert transcripts
    for segment in segments {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&segment.id)
        .bind(&meeting_id)
        .bind(&segment.text)
        .bind(&segment.timestamp)
        .bind(segment.audio_start_time)
        .bind(segment.audio_end_time)
        .bind(segment.duration)
        .bind(segment.confidence)
        .bind(&segment.uncertain_word)
        .bind(segment.uncertain_start)
        .bind(segment.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| anyhow!("Failed to insert transcript: {}", e))?;
    }

    tx.commit()
        .await
        .map_err(|e| anyhow!("Failed to commit transaction: {}", e))?;

    info!(
        "Created meeting '{}' with {} transcripts",
        meeting_id,
        segments.len()
    );

    Ok(meeting_id)
}

/// Get or initialize the Whisper engine
async fn get_or_init_whisper<R: Runtime>(
    app: &AppHandle<R>,
    requested_model: Option<&str>,
) -> Result<Arc<WhisperEngine>> {
    use crate::whisper_engine::commands::WHISPER_ENGINE;

    let engine = {
        let guard = WHISPER_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().cloned()
    };

    match engine {
        Some(e) => {
            let target_model = match requested_model {
                Some(model) => model.to_string(),
                None => get_configured_model(app, "whisper").await?,
            };

            let current_model = e.get_current_model().await;
            let needs_load = match &current_model {
                Some(loaded) => loaded != &target_model,
                None => true,
            };

            if needs_load {
                info!(
                    "Loading Whisper model '{}' (current: {:?})",
                    target_model, current_model
                );

                if let Err(e) = e.discover_models().await {
                    warn!("Model discovery error (continuing): {}", e);
                }

                e.load_model(&target_model)
                    .await
                    .map_err(|e| anyhow!("Failed to load model '{}': {}", target_model, e))?;
            }

            Ok(e)
        }
        None => Err(anyhow!("Whisper engine not initialized")),
    }
}

/// Get or initialize the Parakeet engine
async fn get_or_init_parakeet<R: Runtime>(
    app: &AppHandle<R>,
    requested_model: Option<&str>,
) -> Result<Arc<ParakeetEngine>> {
    use crate::parakeet_engine::commands::PARAKEET_ENGINE;

    let engine = {
        let guard = PARAKEET_ENGINE.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().cloned()
    };

    match engine {
        Some(e) => {
            let target_model = match requested_model {
                Some(model) => model.to_string(),
                None => get_configured_model(app, "parakeet").await?,
            };

            let current_model = e.get_current_model().await;
            let needs_load = match &current_model {
                Some(loaded) => loaded != &target_model,
                None => true,
            };

            if needs_load {
                info!(
                    "Loading Parakeet model '{}' (current: {:?})",
                    target_model, current_model
                );

                if let Err(e) = e.discover_models().await {
                    warn!("Model discovery error (continuing): {}", e);
                }

                e.load_model(&target_model)
                    .await
                    .map_err(|e| anyhow!("Failed to load model '{}': {}", target_model, e))?;
            }

            Ok(e)
        }
        None => Err(anyhow!("Parakeet engine not initialized")),
    }
}

/// Get the configured model from database
async fn get_configured_model<R: Runtime>(app: &AppHandle<R>, provider_type: &str) -> Result<String> {
    let app_state = app
        .try_state::<AppState>()
        .ok_or_else(|| anyhow!("App state not available"))?;

    let result: Option<(String, String)> = sqlx::query_as(
        "SELECT provider, model FROM transcript_settings WHERE id = '1'",
    )
    .fetch_optional(app_state.db_manager.pool())
    .await
    .map_err(|e| anyhow!("Failed to query config: {}", e))?;

    match result {
        Some((provider, model)) => {
            if (provider_type == "whisper" && (provider == "localWhisper" || provider == "whisper"))
                || (provider_type == "parakeet" && provider == "parakeet")
            {
                Ok(model)
            } else {
                // Return default model for the requested type
                Ok(if provider_type == "parakeet" {
                    DEFAULT_PARAKEET_MODEL.to_string()
                } else {
                    DEFAULT_WHISPER_MODEL.to_string()
                })
            }
        }
        None => Ok(if provider_type == "parakeet" {
            DEFAULT_PARAKEET_MODEL.to_string()
        } else {
            DEFAULT_WHISPER_MODEL.to_string()
        }),
    }
}

/// Write metadata.json to a meeting folder (atomic write with temp file)
fn write_import_metadata(
    folder: &Path,
    meeting_id: &str,
    title: &str,
    duration_seconds: f64,
    audio_filename: Option<&str>,
    source: &str,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<()> {
    let metadata_path = folder.join("metadata.json");
    let temp_path = folder.join(".metadata.json.tmp");
    let now = created_at.unwrap_or_else(chrono::Utc::now).to_rfc3339();

    let json = serde_json::json!({
        "version": "1.0",
        "meeting_id": meeting_id,
        "meeting_name": title,
        "created_at": now,
        "completed_at": now,
        "duration_seconds": duration_seconds,
        "audio_file": audio_filename,
        "transcript_file": "transcripts.json",
        "status": "completed",
        "source": source
    });

    let json_string = serde_json::to_string_pretty(&json)?;
    std::fs::write(&temp_path, &json_string)?;
    std::fs::rename(&temp_path, &metadata_path)?;

    info!("Wrote metadata.json to {}", metadata_path.display());
    Ok(())
}

// ============================================================================
// Tauri Commands
// ============================================================================

/// Select an audio file and validate it
#[tauri::command]
pub async fn select_and_validate_audio_command<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Option<AudioFileInfo>, String> {
    info!("Opening file dialog for audio import");

    // Use spawn_blocking to avoid blocking async runtime
    let app_clone = app.clone();
    let file_path = tokio::task::spawn_blocking(move || {
        app_clone
            .dialog()
            .file()
            .add_filter(
                "Audio and transcripts",
                &AUDIO_EXTENSIONS
                    .iter()
                    .chain(TRANSCRIPT_EXTENSIONS.iter())
                    .copied()
                    .collect::<Vec<_>>(),
            )
            .blocking_pick_file()
    })
    .await
    .map_err(|e| format!("File dialog task failed: {}", e))?;

    match file_path {
        Some(path) => {
            let path_str = picked_path(path)?;
            info!("User selected: {}", path_str);

            match validate_audio_file(Path::new(&path_str)) {
                Ok(info) => Ok(Some(info)),
                Err(e) => {
                    error!("Validation failed: {}", e);
                    Err(e.to_string())
                }
            }
        }
        None => {
            info!("User cancelled file selection");
            Ok(None)
        }
    }
}

/// Validate an audio file from a given path (for drag-drop)
#[tauri::command]
pub async fn validate_audio_file_command(path: String) -> Result<AudioFileInfo, String> {
    info!("Validating audio file: {}", path);
    validate_audio_file(Path::new(&path)).map_err(|e| {
        error!("Audio file validation failed for '{}': {:#}", path, e);
        e.to_string()
    })
}

/// Start importing an audio file
#[tauri::command]
pub async fn start_import_audio_command<R: Runtime>(
    app: AppHandle<R>,
    source_path: String,
    title: String,
    language: Option<String>,
    model: Option<String>,
    provider: Option<String>,
    // Import page (v2): the session's tag, applied once the meeting exists.
    // Never sends anything by itself.
    tag: Option<String>,
    // The day the meeting took place (`YYYY-MM-DD` or RFC 3339); defaults to now.
    created_at: Option<String>,
) -> Result<ImportStarted, String> {
    let created_at = parse_meeting_date(created_at.as_deref()).map_err(|e| e.to_string())?;
    // Check if import is already in progress (guard will be acquired in start_import)
    if IMPORT_IN_PROGRESS.load(Ordering::SeqCst) {
        return Err("Import already in progress".to_string());
    }

    // Spawn import in background
    tauri::async_runtime::spawn(async move {
        let tag_app = app.clone();
        let inbox_path = source_path.clone();
        let result = start_import(app, source_path, title, language, model, provider, created_at, None).await;

        match result {
            Ok(done) => {
                if let Some(tag) = tag.filter(|t| !t.trim().is_empty()) {
                    if let Some(state) = tag_app.try_state::<AppState>() {
                        if let Err(e) = crate::database::repositories::tag::TagsRepository::set_meeting_tag(
                            state.db_manager.pool(),
                            &done.meeting_id,
                            Some(&tag),
                        )
                        .await
                        {
                            error!("Failed to tag imported session {}: {}", done.meeting_id, e);
                        }
                    }
                }
            }
            Err(e) => error!("Import failed: {}", e),
        }
        // A file another app sent us lives in the import inbox; it has been read (or failed).
        crate::import_inbox::discard_if_inbox(&tag_app, &inbox_path);
    });

    Ok(ImportStarted {
        message: "Import started".to_string(),
    })
}

/// Cancel ongoing import
#[tauri::command]
pub async fn cancel_import_command() -> Result<(), String> {
    if !is_import_in_progress() {
        return Err("No import in progress".to_string());
    }
    cancel_import();
    Ok(())
}

/// Check if import is in progress
#[tauri::command]
pub async fn is_import_in_progress_command() -> bool {
    is_import_in_progress()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::common::create_transcript_segments;

    #[test]
    fn test_audio_extensions() {
        assert!(AUDIO_EXTENSIONS.contains(&"mp4"));
        assert!(AUDIO_EXTENSIONS.contains(&"wav"));
        assert!(AUDIO_EXTENSIONS.contains(&"mp3"));
        assert!(!AUDIO_EXTENSIONS.contains(&"txt"));
    }

    #[test]
    fn test_create_transcript_segments_empty() {
        let transcripts: Vec<(String, f64, f64)> = vec![];
        let segments = create_transcript_segments(&transcripts);
        assert!(segments.is_empty());
    }

    #[test]
    fn test_create_transcript_segments_single() {
        let transcripts = vec![("Hello world".to_string(), 0.0, 1500.0)];
        let segments = create_transcript_segments(&transcripts);

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].text, "Hello world");
        assert_eq!(segments[0].audio_start_time, Some(0.0));
        assert_eq!(segments[0].audio_end_time, Some(1.5));
    }

    #[test]
    fn test_cancellation_flag() {
        IMPORT_CANCELLED.store(false, Ordering::SeqCst);
        IMPORT_IN_PROGRESS.store(false, Ordering::SeqCst);

        assert!(!is_import_in_progress());

        cancel_import();
        assert!(IMPORT_CANCELLED.load(Ordering::SeqCst));

        // Reset
        IMPORT_CANCELLED.store(false, Ordering::SeqCst);
    }

    #[test]
    fn test_extract_duration_from_metadata_wav() {
        // Test with sample WAV file if available
        let test_path = Path::new("../../backend/whisper.cpp/samples/jfk.wav");
        if test_path.exists() {
            let result = extract_duration_from_metadata(test_path);
            // Should succeed and return a reasonable duration
            assert!(result.is_ok());
            let duration = result.unwrap();
            assert!(duration > 0.0 && duration < 60.0, "Duration {} seems unreasonable", duration);
        }
    }

    #[test]
    fn test_extract_duration_from_metadata_mp3() {
        // Test with sample MP3 file if available
        let test_path = Path::new("../../backend/whisper.cpp/samples/jfk.mp3");
        if test_path.exists() {
            let result = extract_duration_from_metadata(test_path);
            // MP3 files may not have n_frames metadata, so fallback is expected
            // We just verify it doesn't panic
            let _ = result;
        }
    }

    #[test]
    fn test_validate_audio_file_with_metadata() {
        // Test validation with actual audio file
        let test_path = Path::new("../../backend/whisper.cpp/samples/jfk.wav");
        if test_path.exists() {
            let result = validate_audio_file(test_path);
            assert!(result.is_ok());
            let info = result.unwrap();
            assert_eq!(info.format, "WAV");
            assert!(info.duration_seconds > 0.0);
            assert!(info.size_bytes > 0);
        }
    }

    #[test]
    fn test_validate_audio_file_nonexistent() {
        let result = validate_audio_file(Path::new("/nonexistent/file.mp4"));
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("does not exist"));
    }

    #[test]
    fn test_validate_audio_file_wrong_extension() {
        // Create a temporary file with wrong extension
        let temp_dir = std::env::temp_dir();
        let temp_file = temp_dir.join("test_audio.docx");
        let _ = std::fs::write(&temp_file, b"dummy content");

        let result = validate_audio_file(&temp_file);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("Unsupported format"));

        // Cleanup
        let _ = std::fs::remove_file(temp_file);
    }

    #[test]
    fn test_split_segment_at_silence_short_segment() {
        // Segment shorter than max — returned as-is
        let segment = crate::audio::vad::SpeechSegment {
            samples: vec![0.1; 16000], // 1 second
            start_timestamp_ms: 0.0,
            end_timestamp_ms: 1000.0,
            confidence: 0.9,
        };
        let result = split_segment_at_silence(&segment, 25 * 16000);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].samples.len(), 16000);
    }

    #[test]
    fn test_split_segment_at_silence_splits_long_segment() {
        // 60-second segment of low-level noise with a silent gap at ~25s
        let mut samples = vec![0.01f32; 60 * 16000];
        // Insert silence at 25 seconds (sample 400000)
        for i in (25 * 16000)..(25 * 16000 + 3200) {
            samples[i] = 0.0;
        }
        let segment = crate::audio::vad::SpeechSegment {
            samples,
            start_timestamp_ms: 0.0,
            end_timestamp_ms: 60_000.0,
            confidence: 0.9,
        };

        let result = split_segment_at_silence(&segment, 25 * 16000);
        assert!(result.len() >= 2, "Should split into at least 2 segments, got {}", result.len());

        // All sub-segments should have samples
        for (i, seg) in result.iter().enumerate() {
            assert!(!seg.samples.is_empty(), "Segment {} is empty", i);
            assert!(
                seg.start_timestamp_ms < seg.end_timestamp_ms,
                "Segment {} has invalid timestamps: {} >= {}",
                i, seg.start_timestamp_ms, seg.end_timestamp_ms
            );
        }
    }

    #[test]
    fn test_split_segment_at_silence_no_silence_uses_overlap() {
        // Continuous speech (constant energy) — should still split with overlap
        let segment = crate::audio::vad::SpeechSegment {
            samples: vec![0.5f32; 60 * 16000], // 60 seconds of "speech"
            start_timestamp_ms: 0.0,
            end_timestamp_ms: 60_000.0,
            confidence: 0.9,
        };

        let result = split_segment_at_silence(&segment, 25 * 16000);
        assert!(result.len() >= 2);

        // Total samples should exceed input due to overlap
        let total_samples: usize = result.iter().map(|s| s.samples.len()).sum();
        assert!(total_samples >= 60 * 16000, "Overlap should not lose samples");
    }

    #[test]
    fn test_write_transcripts_json() {
        let dir = tempfile::tempdir().unwrap();
        let segments = vec![
            TranscriptSegment {
                id: "t-1".to_string(),
                text: "Hello world".to_string(),
                timestamp: "2024-01-01T00:00:00Z".to_string(),
                audio_start_time: Some(0.0),
                audio_end_time: Some(1.5),
                duration: Some(1.5),
                confidence: None,
                uncertain_word: None,
                uncertain_start: None,
                uncertain_end: None,
            },
            TranscriptSegment {
                id: "t-2".to_string(),
                text: "Second segment".to_string(),
                timestamp: "2024-01-01T00:00:01Z".to_string(),
                audio_start_time: Some(2.0),
                audio_end_time: Some(3.5),
                duration: Some(1.5),
                confidence: None,
                uncertain_word: None,
                uncertain_start: None,
                uncertain_end: None,
            },
        ];

        let result = write_transcripts_json(dir.path(), &segments);
        assert!(result.is_ok(), "write_transcripts_json failed: {:?}", result);

        // Verify file exists and is valid JSON
        let path = dir.path().join("transcripts.json");
        assert!(path.exists());

        let content = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["total_segments"], 2);
        assert_eq!(parsed["version"], "1.0");
        assert_eq!(parsed["segments"][0]["text"], "Hello world");
        assert_eq!(parsed["segments"][1]["text"], "Second segment");
        assert_eq!(parsed["segments"][0]["sequence_id"], 0);
        assert_eq!(parsed["segments"][1]["sequence_id"], 1);

        // Verify temp file was cleaned up
        assert!(!dir.path().join(".transcripts.json.tmp").exists());
    }

    #[test]
    fn test_write_import_metadata() {
        let dir = tempfile::tempdir().unwrap();

        let result = write_import_metadata(
            dir.path(),
            "meeting-123",
            "Test Meeting",
            1800.0,
            Some("audio.mp4"),
            "import",
            None,
        );
        assert!(result.is_ok(), "write_import_metadata failed: {:?}", result);

        let path = dir.path().join("metadata.json");
        assert!(path.exists());

        let content = std::fs::read_to_string(&path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["version"], "1.0");
        assert_eq!(parsed["meeting_id"], "meeting-123");
        assert_eq!(parsed["meeting_name"], "Test Meeting");
        assert_eq!(parsed["duration_seconds"], 1800.0);
        assert_eq!(parsed["audio_file"], "audio.mp4");
        assert_eq!(parsed["status"], "completed");
        assert_eq!(parsed["source"], "import");
    }

    /// Integration test that decodes a real audio file and runs VAD.
    /// Run with: TEST_AUDIO_PATH=/path/to/audio.mp4 cargo test -- --ignored --nocapture
    #[test]
    #[ignore]
    fn test_import_pipeline_decode_vad() {
        let audio_path = std::env::var("TEST_AUDIO_PATH")
            .expect("Set TEST_AUDIO_PATH to run this integration test");

        let path = Path::new(&audio_path);
        assert!(path.exists(), "Audio file not found: {}", audio_path);

        // Step 1: Decode
        println!("Decoding {}...", audio_path);
        let decoded = crate::audio::decoder::decode_audio_file(path)
            .expect("Failed to decode audio file");
        println!(
            "Decoded: {:.2}s, {}Hz, {} channels, {} samples",
            decoded.duration_seconds,
            decoded.sample_rate,
            decoded.channels,
            decoded.samples.len()
        );

        // Step 2: Resample to 16kHz mono
        println!("Resampling to 16kHz mono...");
        let samples = decoded.to_whisper_format();
        println!("Resampled: {} samples ({:.2}s at 16kHz)", samples.len(), samples.len() as f64 / 16000.0);

        // Step 3: Run VAD with both redemption times and compare
        for redemption_ms in [400u32, 2000] {
            println!("\n--- VAD with redemption_time={}ms ---", redemption_ms);
            let segments = crate::audio::vad::get_speech_chunks_with_progress(
                &samples,
                redemption_ms,
                |progress, count| {
                    if progress % 20 == 0 {
                        println!("  VAD progress: {}% ({} segments)", progress, count);
                    }
                    true
                },
            ).expect("VAD failed");

            let total_segments = segments.len();
            println!("Found {} segments", total_segments);

            if !segments.is_empty() {
                let durations: Vec<f64> = segments.iter()
                    .map(|s| s.end_timestamp_ms - s.start_timestamp_ms)
                    .collect();
                let total_speech: f64 = durations.iter().sum();
                let avg = total_speech / durations.len() as f64;
                let min = durations.iter().cloned().fold(f64::INFINITY, f64::min);
                let max = durations.iter().cloned().fold(f64::NEG_INFINITY, f64::max);

                println!(
                    "Stats: avg={:.0}ms, min={:.0}ms, max={:.0}ms, total_speech={:.1}s/{:.1}s ({:.0}%)",
                    avg, min, max,
                    total_speech / 1000.0,
                    decoded.duration_seconds,
                    (total_speech / 1000.0 / decoded.duration_seconds) * 100.0
                );

                // Segments over 25s that would be split
                let oversized = durations.iter().filter(|d| **d > 25_000.0).count();
                println!("Segments >25s (would be split): {}", oversized);

                // Basic sanity checks
                assert!(total_speech > 0.0, "No speech detected");
                for (i, seg) in segments.iter().enumerate() {
                    assert!(!seg.samples.is_empty(), "Segment {} has no samples", i);
                    assert!(
                        seg.end_timestamp_ms > seg.start_timestamp_ms,
                        "Segment {} has invalid timestamps",
                        i
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod trailing_bytes_tests {
    use super::*;

    /// Minimal M4A-shaped file: ftyp + empty mdat + 3 stray bytes must probe
    /// past the atoms instead of failing with "end of stream".
    #[test]
    fn stray_trailing_bytes_are_ignored_for_isobmff() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 0x14, b'f', b't', b'y', b'p', b'M', b'4', b'A', b' ', 0, 0, 0, 0, b'M', b'4', b'A', b' ']);
        bytes.extend_from_slice(&[0, 0, 0, 8, b'm', b'd', b'a', b't']);
        let clean_len = bytes.len() as u64;
        bytes.extend_from_slice(&[0, 0, 0]);
        let path = std::env::temp_dir().join("skjald_trailing_bytes_test.m4a");
        std::fs::write(&path, &bytes).unwrap();

        use std::io::Read;
        let mut src = super::super::decoder::open_media_source(&path).unwrap();
        assert_eq!(src.byte_len(), Some(clean_len));
        let mut out = Vec::new();
        src.read_to_end(&mut out).unwrap();
        assert_eq!(out.len() as u64, clean_len);
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod date_tests {
    use super::parse_meeting_date;
    use chrono::{Datelike, Local};

    #[test]
    fn plain_date_lands_on_that_local_day() {
        let d = parse_meeting_date(Some("2026-03-14")).unwrap().unwrap();
        let local = d.with_timezone(&Local);
        assert_eq!((local.year(), local.month(), local.day()), (2026, 3, 14));
    }

    #[test]
    fn rfc3339_and_empty_and_garbage() {
        assert!(parse_meeting_date(Some("2026-03-14T09:30:00+01:00")).unwrap().is_some());
        assert!(parse_meeting_date(Some("  ")).unwrap().is_none());
        assert!(parse_meeting_date(None).unwrap().is_none());
        assert!(parse_meeting_date(Some("14/03/2026")).is_err());
    }
}

#[cfg(test)]
mod attach_metadata_tests {
    use super::record_audio_in_metadata;

    #[test]
    fn keeps_existing_fields_and_existing_duration() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("metadata.json"),
            r#"{"meeting_name":"Kept","audio_file":null,"duration_seconds":90.0}"#,
        )
        .unwrap();
        record_audio_in_metadata(dir.path(), "audio.m4a", 1800.0).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("metadata.json")).unwrap()).unwrap();
        assert_eq!(v["meeting_name"], "Kept");
        assert_eq!(v["audio_file"], "audio.m4a");
        assert_eq!(v["duration_seconds"], 90.0);
    }

    #[test]
    fn creates_metadata_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        record_audio_in_metadata(dir.path(), "audio.wav", 12.5).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("metadata.json")).unwrap()).unwrap();
        assert_eq!(v["audio_file"], "audio.wav");
        assert_eq!(v["duration_seconds"], 12.5);
    }
}
