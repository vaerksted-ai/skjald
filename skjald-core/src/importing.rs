//! Import: bring an audio file or a text transcript in as a new session, with progress.
//!
//! Owned by the "import" workstream. Moved out of the Tauri crate (`audio/import.rs`,
//! `import_inbox.rs`, `transcript_import.rs`).
//!
//! Everything up to the transcription seam lives here: validation, the meeting folder, copying
//! the file, text-transcript parsing and storage, the database rows, `metadata.json` /
//! `transcripts.json`, progress events and cancellation. Decoding, voice activity detection and
//! the speech-to-text engines belong to the recording stream's engines and are reached through
//! the [`ImportEngine`] trait: the Tauri app implements it over its Whisper / Parakeet stack, a
//! native host registers its own with [`set_engine`]. With no engine, a transcript import still
//! works and an audio import fails with a plain message.
//!
//! Events (same names and payloads as the Tauri app): `import-progress`
//! `{stage, progress_percentage, message}`, `import-complete`
//! `{meeting_id, title, segments_count, duration_seconds}`, `import-error` `{error}`,
//! `import-warning` `{warning, details}`.

pub mod inbox;
pub mod media;
pub mod transcript;
pub mod validate;

pub use validate::{validate_import_file, AudioFileInfo};

use crate::host::Host;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use transcript::{is_transcript_extension, parse_transcript};
use uuid::Uuid;

/// Where recordings and imports live, relative to the app data directory (matches the iOS
/// Tauri layout, so the same folder serves both apps).
pub const RECORDINGS_DIR_NAME: &str = "skjald-recordings";

pub fn default_recordings_dir(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join(RECORDINGS_DIR_NAME)
}

// ---------------------------------------------------------------------------
// Events and results
// ---------------------------------------------------------------------------

/// Progress update (`import-progress`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportProgress {
    /// "copying", "decoding", "resampling", "vad", "transcribing", "saving", "complete".
    pub stage: String,
    pub progress_percentage: u32,
    pub message: String,
}

/// Result of an import (`import-complete`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImportResult {
    pub meeting_id: String,
    pub title: String,
    pub segments_count: usize,
    pub duration_seconds: f64,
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

/// What the person chose on the Import sheet.
#[derive(Debug, Clone, Default)]
pub struct ImportRequest {
    pub source_path: String,
    pub title: String,
    /// Spoken language (Whisper only); `None` is automatic.
    pub language: Option<String>,
    pub model: Option<String>,
    /// "parakeet" or whisper (anything else / `None`).
    pub provider: Option<String>,
    /// The session's tag, applied once the meeting exists. Never sends anything by itself.
    pub tag: Option<String>,
    /// The day the meeting took place; defaults to now.
    pub created_at: Option<chrono::DateTime<chrono::Utc>>,
}

// ---------------------------------------------------------------------------
// The transcription seam
// ---------------------------------------------------------------------------

/// One transcribed line. Times are milliseconds from the start of the audio.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscribedLine {
    pub text: String,
    pub start_ms: f64,
    pub end_ms: f64,
    /// 0..1, from the engine's own word probabilities; `None` when it gave none.
    pub confidence: Option<f32>,
    /// The word the engine was least sure of and where it stands in `text` (Unicode scalar
    /// offsets, end exclusive).
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
}

impl TranscribedLine {
    pub fn plain(text: impl Into<String>, start_ms: f64, end_ms: f64) -> Self {
        TranscribedLine {
            text: text.into(),
            start_ms,
            end_ms,
            confidence: None,
            uncertain_word: None,
            uncertain_start: None,
            uncertain_end: None,
        }
    }
}

/// What an engine is asked for.
#[derive(Debug, Clone, Default)]
pub struct TranscribeRequest {
    pub language: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
}

/// What an engine returns.
#[derive(Debug, Clone, Default)]
pub struct TranscribeOutput {
    pub lines: Vec<TranscribedLine>,
    pub duration_seconds: f64,
    /// A non-fatal note for the person, `(warning, details)` (for example "no speech detected").
    pub warning: Option<(String, String)>,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Progress callback handed to an engine: `(stage, overall percentage, message)`. Returns
/// `false` when the import was cancelled and the engine should stop and return an error.
pub type ProgressFn<'a> = &'a (dyn Fn(&str, u32, &str) -> bool + Send + Sync);

/// Decoding, voice activity detection and speech-to-text for a file. Owned by whoever owns the
/// inference engines; implemented over Whisper / Parakeet in the Tauri app.
pub trait ImportEngine: Send + Sync {
    /// Blocking; the core calls it from a blocking thread. Report progress between 15 and 80.
    fn transcribe(
        &self,
        audio: &Path,
        request: &TranscribeRequest,
        progress: ProgressFn<'_>,
    ) -> Result<TranscribeOutput>;

    /// Which engine(s) and language read the file just transcribed (`meetings.transcription_engines`). Asked right after
    /// [`ImportEngine::transcribe`] returns; an engine that does not say leaves the meeting without a record.
    fn speech_record(&self) -> crate::recording::save::SpeechRecord {
        Default::default()
    }

    /// After the meeting and its files are saved (the Tauri app regenerates its Markdown copy).
    fn after_saved<'a>(&'a self, _meeting_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// After the job, whatever its outcome (the Tauri app unloads the model).
    fn after_batch<'a>(&'a self, _request: &'a TranscribeRequest) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

static ENGINE: RwLock<Option<Arc<dyn ImportEngine>>> = RwLock::new(None);

/// Registers the engine a native host imports with (or removes it with `None`).
pub fn set_engine(engine: Option<Arc<dyn ImportEngine>>) {
    if let Ok(mut slot) = ENGINE.write() {
        *slot = engine;
    }
}

pub fn engine() -> Option<Arc<dyn ImportEngine>> {
    ENGINE.read().ok().and_then(|slot| slot.clone())
}

// ---------------------------------------------------------------------------
// Running state
// ---------------------------------------------------------------------------

static IMPORT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);
static IMPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

pub fn is_import_in_progress() -> bool {
    IMPORT_IN_PROGRESS.load(Ordering::SeqCst)
}

/// Asks the running import to stop at its next checkpoint.
pub fn cancel_import() {
    IMPORT_CANCELLED.store(true, Ordering::SeqCst);
}

fn cancelled() -> bool {
    IMPORT_CANCELLED.load(Ordering::SeqCst)
}

/// RAII guard for the in-progress flag: cleared even if the import panics or returns early.
struct ImportGuard;

impl ImportGuard {
    fn acquire() -> Result<Self> {
        if IMPORT_IN_PROGRESS.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Err(anyhow!("Import already in progress"));
        }
        Ok(ImportGuard)
    }
}

impl Drop for ImportGuard {
    fn drop(&mut self) {
        IMPORT_IN_PROGRESS.store(false, Ordering::SeqCst);
    }
}

fn emit_progress(host: &dyn Host, stage: &str, progress: u32, message: &str) {
    host.emit(
        "import-progress",
        serde_json::json!(ImportProgress {
            stage: stage.to_string(),
            progress_percentage: progress,
            message: message.to_string(),
        }),
    );
}

// ---------------------------------------------------------------------------
// Entry point
// ---------------------------------------------------------------------------

/// Everything an import needs from its host.
pub struct ImportContext {
    pub host: Arc<dyn Host>,
    pub pool: SqlitePool,
    /// Parent of the new meeting folder.
    pub recordings_dir: PathBuf,
    /// For audio. `None` makes an audio import fail with a clear message.
    pub engine: Option<Arc<dyn ImportEngine>>,
}

/// Runs an import to the end, emitting `import-progress` and finally `import-complete` or
/// `import-error`. Only one import runs at a time. Returns the new session.
pub async fn start_import(
    ctx: &ImportContext,
    request: ImportRequest,
    origin: Option<ImportOrigin>,
) -> Result<ImportResult> {
    let _guard = ImportGuard::acquire()?;
    IMPORT_CANCELLED.store(false, Ordering::SeqCst);

    let transcribe_request = TranscribeRequest {
        language: request.language.clone(),
        model: request.model.clone(),
        provider: request.provider.clone(),
    };
    let tag = request.tag.clone();
    let result = run_import(ctx, request, origin.as_ref()).await;

    if let Some(engine) = &ctx.engine {
        engine.after_batch(&transcribe_request).await;
    }

    match result {
        Ok(done) => {
            if let Some(tag) = tag.filter(|t| !t.trim().is_empty()) {
                if let Err(e) =
                    crate::database::repositories::tag::TagsRepository::set_meeting_tag(&ctx.pool, &done.meeting_id, Some(&tag)).await
                {
                    ctx.host.emit(
                        "import-warning",
                        serde_json::json!({ "warning": "The session could not be tagged", "details": e.to_string() }),
                    );
                }
            }
            ctx.host.emit("import-complete", serde_json::json!(done));
            Ok(done)
        }
        Err(e) => {
            ctx.host.emit("import-error", serde_json::json!({ "error": e.to_string() }));
            Err(e)
        }
    }
}

async fn run_import(ctx: &ImportContext, request: ImportRequest, origin: Option<&ImportOrigin>) -> Result<ImportResult> {
    let source = PathBuf::from(&request.source_path);
    if !source.exists() {
        return Err(anyhow!("Source file not found: {}", source.display()));
    }
    let title = {
        let t = request.title.trim();
        if t.is_empty() {
            source.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported Audio").to_string()
        } else {
            t.to_string()
        }
    };

    if source.extension().and_then(|e| e.to_str()).map_or(false, is_transcript_extension) {
        return run_transcript_import(ctx, source, title, request.created_at).await;
    }

    // Skjald Cloud (chosen and connected) replaces decode, VAD and transcription, so an audio
    // import needs no engine on this device then.
    let cloud = crate::cloud::run::processor_if_cloud(&ctx.pool).await;
    let engine = ctx.engine.clone();
    if cloud.is_none() && engine.is_none() {
        return Err(anyhow!("Transcribing audio is not available yet. Import a text transcript instead."));
    }
    let host: &dyn Host = ctx.host.as_ref();

    emit_progress(host, "copying", 5, "Creating meeting folder...");
    if cancelled() {
        return Err(anyhow!("Import cancelled"));
    }

    let meeting_folder = create_meeting_folder(&ctx.recordings_dir, &title)?;
    let outcome = import_audio_into(ctx, engine.as_ref(), cloud, &source, &meeting_folder, &title, &request, origin).await;
    if outcome.is_err() {
        let _ = std::fs::remove_dir_all(&meeting_folder);
    }
    outcome
}

#[allow(clippy::too_many_arguments)]
async fn import_audio_into(
    ctx: &ImportContext,
    engine: Option<&Arc<dyn ImportEngine>>,
    cloud: Option<crate::cloud::client::HttpCloudProcessor>,
    source: &Path,
    meeting_folder: &Path,
    title: &str,
    request: &ImportRequest,
    origin: Option<&ImportOrigin>,
) -> Result<ImportResult> {
    let host: &dyn Host = ctx.host.as_ref();
    emit_progress(host, "copying", 10, "Copying audio file...");

    let dest_filename = format!("audio.{}", source.extension().and_then(|e| e.to_str()).unwrap_or("mp4"));
    let dest_path = meeting_folder.join(&dest_filename);
    let (src, dst) = (source.to_path_buf(), dest_path.clone());
    tokio::task::spawn_blocking(move || std::fs::copy(&src, &dst))
        .await
        .map_err(|e| anyhow!("Copy task join error: {}", e))?
        .map_err(|e| anyhow!("Failed to copy audio file: {}", e))?;
    if cancelled() {
        return Err(anyhow!("Import cancelled"));
    }

    // What the cloud brings besides the lines: the outcome, and who spoke.
    let mut cloud_extra: Option<(serde_json::Value, Vec<crate::cloud::speakers::SpeakerLine>, Vec<crate::cloud::processing::CloudSpeaker>)> = None;
    let output = match (&cloud, engine) {
        (Some(processor), _) => {
            emit_progress(host, "transcribing", 30, "Sending the audio to Skjald Cloud...");
            let progress_host = ctx.host.clone();
            let language = request.language.clone();
            let input = crate::cloud::jobs::JobInput {
                audio_path: &dest_path,
                language: language.as_deref().filter(|l| !l.is_empty() && *l != "auto" && *l != "auto-translate"),
                watch: origin.map_or(false, |o| o.source == "watch"),
                summary_language: None,
                vocabulary: Vec::new(),
                markers_ms: Vec::new(),
                speaker_count: None,
                attendees: Vec::new(),
            };
            let out = crate::cloud::jobs::run_job(
                processor,
                &input,
                None,
                Arc::new(cancelled),
                std::time::Duration::from_secs(3),
                move |done, total| {
                    let pct = if total > 0.0 { 30 + ((done / total).min(1.0) * 50.0) as u32 } else { 30 };
                    emit_progress(progress_host.as_ref(), "transcribing", pct, "Skjald Cloud is writing it up...");
                },
            )
            .await
            .map_err(|e| anyhow!("{e}"))?;
            cloud_extra = Some((out.outcome.clone(), out.speaker_lines.clone(), out.speakers.clone()));
            TranscribeOutput {
                lines: out.lines.iter().map(|(t, s, e)| TranscribedLine::plain(t.clone(), *s, *e)).collect(),
                duration_seconds: out.duration_seconds,
                warning: None,
            }
        }
        (None, Some(engine)) => {
            let transcribe_request = TranscribeRequest {
                language: request.language.clone(),
                model: request.model.clone(),
                provider: request.provider.clone(),
            };
            let progress_host = ctx.host.clone();
            let engine_for_job = engine.clone();
            let audio = dest_path.clone();
            tokio::task::spawn_blocking(move || {
                let report = move |stage: &str, pct: u32, msg: &str| {
                    emit_progress(progress_host.as_ref(), stage, pct, msg);
                    !cancelled()
                };
                engine_for_job.transcribe(&audio, &transcribe_request, &report)
            })
            .await
            .map_err(|e| anyhow!("Transcription task join error: {}", e))??
        }
        (None, None) => return Err(anyhow!("Transcribing audio is not available yet. Import a text transcript instead.")),
    };

    if cancelled() {
        return Err(anyhow!("Import cancelled"));
    }
    if let Some((warning, details)) = &output.warning {
        host.emit("import-warning", serde_json::json!({ "warning": warning, "details": details }));
    }

    emit_progress(host, "saving", 85, "Creating meeting...");
    let lines = stored_lines(&output.lines);
    let meeting_id =
        create_meeting_with_transcripts(&ctx.pool, title, &lines, &meeting_folder.to_string_lossy(), request.created_at, origin).await?;

    emit_progress(host, "saving", 90, "Writing transcript files...");
    let _ = write_transcripts_json(meeting_folder, &lines);
    let _ = write_import_metadata(
        meeting_folder,
        &meeting_id,
        title,
        output.duration_seconds,
        Some(&dest_filename),
        "import",
        request.created_at,
    );
    if let Some(engine) = engine {
        crate::recording::save::store_speech_record(&ctx.pool, &meeting_id, &engine.speech_record()).await;
        engine.after_saved(&meeting_id).await;
    }
    match &cloud_extra {
        Some((outcome, speaker_lines, speakers)) => {
            // The cloud's voices, matched with the voice prints on this device (never uploaded).
            let remember = crate::settings::store::remember_voices(&ctx.host.app_data_dir());
            if let Err(e) = crate::cloud::speakers::apply(&ctx.pool, remember, &meeting_id, speaker_lines, speakers).await {
                log::warn!("Could not store the cloud speakers for {}: {}", meeting_id, e);
            }
            // A failed outcome does not fail the import: the transcript is saved and the outcome
            // can be written again from the session.
            let env = crate::outcome::OutcomeEnv {
                host: ctx.host.clone(),
                builtin: None,
                hooks: Arc::new(crate::outcome::NoHooks),
            };
            if let Err(e) = crate::cloud::run::store_outcome(&env, &ctx.pool, &meeting_id, outcome).await {
                log::warn!("Could not store the cloud outcome for {}: {}", meeting_id, e);
            }
        }
        // Who spoke: runs in the background (engines-onnx), a no-op without the engines.
        None => crate::engines::after_session_saved(ctx.host.clone(), ctx.pool.clone(), &meeting_id),
    }

    emit_progress(host, "complete", 100, "Import complete");
    Ok(ImportResult {
        meeting_id,
        title: title.to_string(),
        segments_count: lines.len(),
        duration_seconds: output.duration_seconds,
    })
}

/// Import a text transcript (SRT, VTT, TXT) as a new meeting. No audio is involved: nothing is
/// transcribed and the meeting has no recording until one is attached.
async fn run_transcript_import(
    ctx: &ImportContext,
    source: PathBuf,
    title: String,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<ImportResult> {
    let host: &dyn Host = ctx.host.as_ref();
    let pool = &ctx.pool;
    emit_progress(host, "copying", 10, "Reading the transcript...");

    let src = source.clone();
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(&src))
        .await
        .map_err(|e| anyhow!("Read task join error: {}", e))?
        .map_err(|e| anyhow!("Failed to read transcript: {}", e))?;
    let parsed = parse_transcript(&bytes)?;
    let duration_seconds = parsed.duration_seconds();
    if cancelled() {
        return Err(anyhow!("Import cancelled"));
    }

    let meeting_folder = create_meeting_folder(&ctx.recordings_dir, &title)?;
    let outcome = async {
        // Keep the original next to the parsed copy. "source.<ext>" is not an audio extension,
        // so `find_audio_file` never mistakes it for a recording.
        let ext = source.extension().and_then(|e| e.to_str()).unwrap_or("txt").to_lowercase();
        let _ = std::fs::write(meeting_folder.join(format!("source.{}", ext)), &bytes);

        emit_progress(host, "saving", 60, "Creating meeting...");
        let lines: Vec<TranscribedLine> = parsed
            .lines
            .iter()
            .map(|l| TranscribedLine::plain(l.text.clone(), l.start_seconds * 1000.0, l.end_seconds * 1000.0))
            .collect();
        let stored = stored_lines(&lines);
        let meeting_id =
            create_meeting_with_transcripts(pool, &title, &stored, &meeting_folder.to_string_lossy(), created_at, None).await?;

        assign_file_speakers(pool, &meeting_id, &stored, parsed.lines.iter().map(|l| l.speaker.as_deref())).await?;

        emit_progress(host, "saving", 90, "Writing transcript files...");
        let _ = write_transcripts_json(&meeting_folder, &stored);
        let _ = write_import_metadata(&meeting_folder, &meeting_id, &title, duration_seconds, None, "import", created_at);
        if let Some(engine) = &ctx.engine {
            engine.after_saved(&meeting_id).await;
        }
        Ok::<_, anyhow::Error>(meeting_id)
    }
    .await;
    let meeting_id = match outcome {
        Ok(id) => id,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&meeting_folder);
            return Err(e);
        }
    };

    emit_progress(host, "complete", 100, "Import complete");
    Ok(ImportResult { meeting_id, title, segments_count: stored_len(&parsed.lines), duration_seconds })
}

fn stored_len(lines: &[transcript::ParsedLine]) -> usize {
    lines.len()
}

/// Speaker labels from a transcript file: one speaker per distinct name, assigned to its lines.
async fn assign_file_speakers<'a>(
    pool: &SqlitePool,
    meeting_id: &str,
    stored: &[StoredLine],
    names: impl Iterator<Item = Option<&'a str>>,
) -> Result<()> {
    use std::collections::HashMap;
    let mut speaker_ids: HashMap<&str, String> = HashMap::new();
    let mut assignments: Vec<(&str, String)> = Vec::new();
    for (line, name) in stored.iter().zip(names) {
        let Some(name) = name else { continue };
        let id = match speaker_ids.get(name) {
            Some(id) => id.clone(),
            None => {
                let id = format!("speaker-{}", Uuid::new_v4());
                let now = chrono::Utc::now();
                sqlx::query(
                    "INSERT INTO speakers (id, display_name, voiceprint, embedding_model, created_at, updated_at)
                     VALUES (?, ?, NULL, NULL, ?, ?)",
                )
                .bind(&id)
                .bind(name)
                .bind(now)
                .bind(now)
                .execute(pool)
                .await
                .map_err(|e| anyhow!("Failed to create speaker '{}': {}", name, e))?;
                speaker_ids.insert(name, id.clone());
                id
            }
        };
        assignments.push((line.id.as_str(), id));
    }
    if assignments.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await.map_err(|e| anyhow!("Failed to assign speakers: {}", e))?;
    for (transcript_id, speaker_id) in &assignments {
        sqlx::query("UPDATE transcripts SET speaker_id = ? WHERE id = ?")
            .bind(speaker_id)
            .bind(transcript_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| anyhow!("Failed to assign speakers: {}", e))?;
    }
    sqlx::query("UPDATE meetings SET diarization_status = 'completed' WHERE id = ?")
        .bind(meeting_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| anyhow!("Failed to assign speakers: {}", e))?;
    tx.commit().await.map_err(|e| anyhow!("Failed to assign speakers: {}", e))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Dates, folders, files, rows
// ---------------------------------------------------------------------------

/// The date a session took place, from the import sheet: a full RFC 3339 instant, or a plain
/// `YYYY-MM-DD` (taken as noon in the local time zone, so the day never slips across midnight
/// when shown in another zone).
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

/// Safe as one path component.
pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Creates `<base>/<Title>_<YYYY-MM-DD_HH-MM>/` (with `-2`, `-3` ... if it already exists, so
/// two imports in the same minute never share a folder).
pub fn create_meeting_folder(base: &Path, title: &str) -> Result<PathBuf> {
    let stamp = chrono::Utc::now().format("%Y-%m-%d_%H-%M").to_string();
    let name = sanitize_filename(title);
    let name = if name.is_empty() { "Imported Audio".to_string() } else { name };
    let mut folder = base.join(format!("{}_{}", name, stamp));
    let mut n = 2;
    while folder.exists() {
        folder = base.join(format!("{}_{}-{}", name, stamp, n));
        n += 1;
    }
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// A line as stored.
#[derive(Debug, Clone)]
struct StoredLine {
    id: String,
    text: String,
    timestamp: String,
    audio_start_time: f64,
    audio_end_time: f64,
    duration: f64,
    confidence: Option<f32>,
    uncertain_word: Option<String>,
    uncertain_start: Option<u32>,
    uncertain_end: Option<u32>,
}

fn stored_lines(lines: &[TranscribedLine]) -> Vec<StoredLine> {
    let now = chrono::Utc::now().to_rfc3339();
    lines
        .iter()
        .map(|l| {
            let start = l.start_ms / 1000.0;
            let end = l.end_ms / 1000.0;
            StoredLine {
                id: format!("transcript-{}", Uuid::new_v4()),
                text: l.text.trim().to_string(),
                timestamp: now.clone(),
                audio_start_time: start,
                audio_end_time: end,
                duration: end - start,
                confidence: l.confidence,
                uncertain_word: l.uncertain_word.clone(),
                uncertain_start: l.uncertain_start,
                uncertain_end: l.uncertain_end,
            }
        })
        .collect()
}

/// Write transcripts.json to a meeting folder (atomic write with temp file).
fn write_transcripts_json(folder: &Path, lines: &[StoredLine]) -> Result<()> {
    let json = serde_json::json!({
        "version": "1.0",
        "last_updated": chrono::Utc::now().to_rfc3339(),
        "total_segments": lines.len(),
        "segments": lines.iter().enumerate().map(|(i, s)| {
            serde_json::json!({
                "id": s.id,
                "text": s.text,
                "timestamp": s.timestamp,
                "audio_start_time": s.audio_start_time,
                "audio_end_time": s.audio_end_time,
                "duration": s.duration,
                "sequence_id": i
            })
        }).collect::<Vec<_>>()
    });
    let temp = folder.join(".transcripts.json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(&json)?)?;
    std::fs::rename(&temp, folder.join("transcripts.json"))?;
    Ok(())
}

/// Write metadata.json to a meeting folder (atomic write with temp file).
fn write_import_metadata(
    folder: &Path,
    meeting_id: &str,
    title: &str,
    duration_seconds: f64,
    audio_filename: Option<&str>,
    source: &str,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
) -> Result<()> {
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
    let temp = folder.join(".metadata.json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(&json)?)?;
    std::fs::rename(&temp, folder.join("metadata.json"))?;
    Ok(())
}

/// Create a new meeting with its lines, in one transaction.
async fn create_meeting_with_transcripts(
    pool: &SqlitePool,
    title: &str,
    lines: &[StoredLine],
    folder_path: &str,
    created_at: Option<chrono::DateTime<chrono::Utc>>,
    origin: Option<&ImportOrigin>,
) -> Result<String> {
    let meeting_id = format!("meeting-{}", Uuid::new_v4());
    let now = chrono::Utc::now();
    let created = created_at.unwrap_or(now);

    let mut tx = pool.begin().await.map_err(|e| anyhow!("Failed to start transaction: {}", e))?;
    sqlx::query(
        "INSERT INTO meetings (id, title, created_at, updated_at, folder_path, source, watch_id)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&meeting_id)
    .bind(title)
    .bind(created)
    .bind(now)
    .bind(folder_path)
    .bind(origin.map(|o| o.source).unwrap_or("import"))
    .bind(origin.and_then(|o| o.watch_id.as_deref()))
    .execute(&mut *tx)
    .await
    .map_err(|e| anyhow!("Failed to create meeting: {}", e))?;

    for line in lines {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration,
                                      confidence, uncertain_word, uncertain_start, uncertain_end)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&line.id)
        .bind(&meeting_id)
        .bind(&line.text)
        .bind(&line.timestamp)
        .bind(line.audio_start_time)
        .bind(line.audio_end_time)
        .bind(line.duration)
        .bind(line.confidence)
        .bind(&line.uncertain_word)
        .bind(line.uncertain_start)
        .bind(line.uncertain_end)
        .execute(&mut *tx)
        .await
        .map_err(|e| anyhow!("Failed to insert transcript: {}", e))?;
    }
    // Dormant: nothing is recorded unless sync is on.
    crate::sync::journal::record_meeting_all(&mut tx, &meeting_id, false).await.map_err(|e| anyhow!("Failed to record the import for sync: {}", e))?;
    tx.commit().await.map_err(|e| anyhow!("Failed to commit transaction: {}", e))?;
    Ok(meeting_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use std::sync::Mutex;

    /// Serialises the tests that run an import: the in-progress and cancel flags are process-wide.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[derive(Default)]
    struct RecordingHost {
        events: Mutex<Vec<(String, serde_json::Value)>>,
        dir: PathBuf,
    }
    impl Host for RecordingHost {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }
        fn app_data_dir(&self) -> PathBuf {
            self.dir.clone()
        }
    }
    impl RecordingHost {
        fn names(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
        }
    }

    struct FakeEngine {
        fail: bool,
        cancel_midway: bool,
        saved: Mutex<Vec<String>>,
    }
    impl ImportEngine for FakeEngine {
        fn transcribe(&self, audio: &Path, _r: &TranscribeRequest, progress: ProgressFn<'_>) -> Result<TranscribeOutput> {
            assert!(audio.exists(), "the engine is handed the copied file");
            progress("transcribing", 40, "working");
            if self.cancel_midway {
                cancel_import();
            }
            if !progress("transcribing", 60, "working") {
                return Err(anyhow!("Import cancelled"));
            }
            if self.fail {
                return Err(anyhow!("engine exploded"));
            }
            let mut line = TranscribedLine::plain("  Hello world  ", 0.0, 1500.0);
            line.confidence = Some(0.9);
            Ok(TranscribeOutput {
                lines: vec![line, TranscribedLine::plain("Second", 2000.0, 3500.0)],
                duration_seconds: 4.0,
                warning: None,
            })
        }
        fn after_saved<'a>(&'a self, id: &'a str) -> BoxFuture<'a, ()> {
            self.saved.lock().unwrap().push(id.to_string());
            Box::pin(async {})
        }
    }

    fn fake(fail: bool, cancel_midway: bool) -> Arc<FakeEngine> {
        Arc::new(FakeEngine { fail, cancel_midway, saved: Mutex::new(Vec::new()) })
    }

    async fn ctx(dir: &Path, engine: Option<Arc<dyn ImportEngine>>) -> (ImportContext, Arc<RecordingHost>) {
        let host = Arc::new(RecordingHost { events: Mutex::new(Vec::new()), dir: dir.to_path_buf() });
        let ctx = ImportContext {
            host: host.clone(),
            pool: test_pool().await,
            recordings_dir: dir.join("rec"),
            engine,
        };
        (ctx, host)
    }

    fn request(path: &Path) -> ImportRequest {
        ImportRequest { source_path: path.to_string_lossy().into(), title: "Standup".into(), ..Default::default() }
    }

    #[tokio::test]
    async fn audio_import_goes_through_the_engine_and_stores_the_session() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("memo.m4a");
        std::fs::write(&audio, b"audio").unwrap();
        let engine = fake(false, false);
        let (ctx, host) = ctx(dir.path(), Some(engine.clone())).await;
        let mut req = request(&audio);
        req.tag = Some("Team".into());

        let done = start_import(&ctx, req, None).await.unwrap();
        assert_eq!(done.segments_count, 2);
        assert_eq!(done.duration_seconds, 4.0);

        let (src, tag): (String, Option<String>) = sqlx::query_as("SELECT source, tag FROM meetings WHERE id = ?")
            .bind(&done.meeting_id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        assert_eq!(src, "import");
        assert_eq!(tag.as_deref(), Some("Team"));
        let rows: Vec<(String, Option<f64>, Option<f64>)> =
            sqlx::query_as("SELECT transcript, confidence, audio_end_time FROM transcripts WHERE meeting_id = ? ORDER BY audio_start_time")
                .bind(&done.meeting_id)
                .fetch_all(&ctx.pool)
                .await
                .unwrap();
        assert_eq!(rows[0].0, "Hello world");
        assert!((rows[0].1.unwrap() - 0.9).abs() < 1e-6);
        assert_eq!(rows[0].2, Some(1.5));

        let folder: String = sqlx::query_scalar("SELECT folder_path FROM meetings WHERE id = ?")
            .bind(&done.meeting_id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        let folder = PathBuf::from(folder);
        assert!(folder.join("audio.m4a").exists());
        assert!(folder.join("transcripts.json").exists());
        let meta: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(folder.join("metadata.json")).unwrap()).unwrap();
        assert_eq!(meta["audio_file"], "audio.m4a");
        assert_eq!(meta["source"], "import");

        assert_eq!(engine.saved.lock().unwrap().as_slice(), &[done.meeting_id.clone()]);
        let names = host.names();
        assert!(names.contains(&"import-progress".to_string()));
        assert_eq!(names.last().unwrap(), "import-complete");
        assert!(!is_import_in_progress());
    }

    #[tokio::test]
    async fn failure_emits_import_error_and_leaves_no_folder_or_session() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("memo.m4a");
        std::fs::write(&audio, b"audio").unwrap();
        let (ctx, host) = ctx(dir.path(), Some(fake(true, false))).await;

        let err = start_import(&ctx, request(&audio), None).await.unwrap_err();
        assert!(err.to_string().contains("engine exploded"));
        assert_eq!(host.names().last().unwrap(), "import-error");
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings").fetch_one(&ctx.pool).await.unwrap();
        assert_eq!(n, 0);
        let leftovers = std::fs::read_dir(dir.path().join("rec")).map(|d| d.count()).unwrap_or(0);
        assert_eq!(leftovers, 0);
        assert!(!is_import_in_progress(), "the guard is released after a failure");
    }

    #[tokio::test]
    async fn cancelling_stops_the_import_and_cleans_up() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("memo.m4a");
        std::fs::write(&audio, b"audio").unwrap();
        let (ctx, _host) = ctx(dir.path(), Some(fake(false, true))).await;
        let err = start_import(&ctx, request(&audio), None).await.unwrap_err();
        assert!(err.to_string().contains("cancelled"));
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meetings").fetch_one(&ctx.pool).await.unwrap();
        assert_eq!(n, 0);
        // The next import starts with a clean flag.
        let engine = fake(false, false);
        let (ctx2, _) = self::ctx(dir.path(), Some(engine)).await;
        assert!(start_import(&ctx2, request(&audio), None).await.is_ok());
    }

    #[tokio::test]
    async fn audio_without_an_engine_says_so() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let audio = dir.path().join("memo.m4a");
        std::fs::write(&audio, b"audio").unwrap();
        let (ctx, host) = ctx(dir.path(), None).await;
        let err = start_import(&ctx, request(&audio), None).await.unwrap_err();
        assert!(err.to_string().contains("not available"));
        assert_eq!(host.names().last().unwrap(), "import-error");
    }

    #[tokio::test]
    async fn transcript_import_needs_no_engine_and_names_speakers() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("call.vtt");
        std::fs::write(
            &file,
            "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nAnna: Hello there\n\n00:00:03.500 --> 00:00:05.000\nBen: Hi Anna\n\n00:00:05.500 --> 00:00:07.000\nAnna: Shall we begin\n",
        )
        .unwrap();
        let (ctx, host) = ctx(dir.path(), None).await;
        let done = start_import(&ctx, request(&file), None).await.unwrap();
        assert_eq!(done.segments_count, 3);
        assert!((done.duration_seconds - 7.0).abs() < 0.01);

        let speakers: i64 = sqlx::query_scalar(
            "SELECT COUNT(DISTINCT speaker_id) FROM transcripts WHERE meeting_id = ? AND speaker_id IS NOT NULL",
        )
        .bind(&done.meeting_id)
        .fetch_one(&ctx.pool)
        .await
        .unwrap();
        assert_eq!(speakers, 2);
        let status: String = sqlx::query_scalar("SELECT diarization_status FROM meetings WHERE id = ?")
            .bind(&done.meeting_id)
            .fetch_one(&ctx.pool)
            .await
            .unwrap();
        assert_eq!(status, "completed");
        let folder: String =
            sqlx::query_scalar("SELECT folder_path FROM meetings WHERE id = ?").bind(&done.meeting_id).fetch_one(&ctx.pool).await.unwrap();
        assert!(PathBuf::from(folder).join("source.vtt").exists());
        assert_eq!(host.names().last().unwrap(), "import-complete");
    }

    #[tokio::test]
    async fn a_second_import_is_refused_while_one_runs() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let guard = ImportGuard::acquire().unwrap();
        assert!(ImportGuard::acquire().is_err());
        assert!(is_import_in_progress());
        drop(guard);
        assert!(!is_import_in_progress());
    }

    #[test]
    fn folders_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let a = create_meeting_folder(dir.path(), "A/B").unwrap();
        let b = create_meeting_folder(dir.path(), "A/B").unwrap();
        assert_ne!(a, b);
        assert!(a.file_name().unwrap().to_string_lossy().starts_with("A_B_"));
    }

    #[test]
    fn meeting_dates() {
        use chrono::{Datelike, Local};
        let d = parse_meeting_date(Some("2026-03-14")).unwrap().unwrap();
        let local = d.with_timezone(&Local);
        assert_eq!((local.year(), local.month(), local.day()), (2026, 3, 14));
        assert!(parse_meeting_date(Some("2026-03-14T09:30:00+01:00")).unwrap().is_some());
        assert!(parse_meeting_date(Some("  ")).unwrap().is_none());
        assert!(parse_meeting_date(None).unwrap().is_none());
        assert!(parse_meeting_date(Some("14/03/2026")).is_err());
    }

    #[test]
    fn metadata_file_shape() {
        let dir = tempfile::tempdir().unwrap();
        write_import_metadata(dir.path(), "meeting-123", "Test", 1800.0, Some("audio.mp4"), "import", None).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("metadata.json")).unwrap()).unwrap();
        assert_eq!(v["meeting_id"], "meeting-123");
        assert_eq!(v["duration_seconds"], 1800.0);
        assert!(!dir.path().join(".metadata.json.tmp").exists());
    }
}
