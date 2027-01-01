//! Writing the outcome: the summary pipeline's orchestration, moved out of the Tauri crate
//! (`summary/service.rs`, `api_process_transcript`, `api_write_outcome`).
//!
//! The pipeline itself (chunking, prompts, providers) is `crate::llm`. This module owns what
//! surrounds it: the per-meeting summary process row, cancellation, the cache of the English
//! pass, and the events (`outcome-written`, `outcome-failed`). Host-specific work after a
//! successful write (markdown export, tag-rule auto-send, the "outcome ready" notification) is
//! behind `OutcomeHooks`; the model for the built-in provider is behind `BuiltinGenerator`.

use crate::database::repositories::recording_extras::RecordingExtrasRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::database::repositories::transcript_chunk::TranscriptChunksRepository;
use crate::host::Host;
use crate::llm::builtin::{BoxFuture, BuiltinGenerator};
use crate::llm::client::LLMProvider;
use crate::llm::config;
use crate::llm::language_detection::{detect_summary_language, main_language_among};
use crate::llm::metadata::read_detected_summary_language_from_metadata;
use crate::llm::ollama_metadata::ModelMetadataCache;
use crate::llm::processor::{
    clean_llm_markdown_detailed, extract_meeting_name_from_markdown, generate_meeting_summary,
    language_name_from_code, require_visible_markdown, SummaryProgress,
};
use crate::llm::templates::{self, Template};
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

pub const OUTCOME_WRITTEN: &str = "outcome-written";
pub const OUTCOME_FAILED: &str = "outcome-failed";
/// The write-up stopped to wait for the app to come to the front, or went on again. The payload is
/// `{ "meetingId", "waiting" }`; the Processing screen shows a plain line while `waiting` is true.
pub const OUTCOME_WAITING: &str = "outcome-waiting";

/// The desktop's default summary template: Summary / Key Decisions / Action Items, which is
/// what the outcome parser splits.
pub const OUTCOME_TEMPLATE: &str = "standard_meeting";

/// The same notes for the small on-device models: a 1B model told to quote the transcript, add a
/// timestamp and an owner to every task garbles or invents them. Below this file size the built-in
/// model gets the short template (gemma3:1b, qwen3.5:2b); everything else, including every cloud
/// model, keeps the full one.
pub const OUTCOME_TEMPLATE_COMPACT: &str = "standard_meeting_compact";
const SMALL_MODEL_MAX_MB: u64 = 1500;

/// The template an outcome is written with for this provider and model.
pub fn outcome_template_for(provider: &str, model: &str) -> &'static str {
    let small = provider == "builtin-ai"
        && crate::llm::builtin_models::get_model_by_name(model).is_some_and(|m| m.size_mb < SMALL_MODEL_MAX_MB);
    if small {
        OUTCOME_TEMPLATE_COMPACT
    } else {
        OUTCOME_TEMPLATE
    }
}

/// Host work after an outcome is saved. Awaited before `outcome-written` is emitted.
pub trait OutcomeHooks: Send + Sync {
    fn outcome_written<'a>(&'a self, pool: &'a SqlitePool, meeting_id: &'a str) -> BoxFuture<'a, ()>;
}

/// No host work.
pub struct NoHooks;

impl OutcomeHooks for NoHooks {
    fn outcome_written<'a>(&'a self, _pool: &'a SqlitePool, _meeting_id: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// What a host provides to the pipeline. Cheap to clone.
#[derive(Clone)]
pub struct OutcomeEnv {
    pub host: Arc<dyn Host>,
    /// The on-device model, when the host has one.
    pub builtin: Option<Arc<dyn BuiltinGenerator>>,
    pub hooks: Arc<dyn OutcomeHooks>,
}

impl OutcomeEnv {
    pub fn emit_outcome_written(&self, meeting_id: &str) {
        self.host.emit(OUTCOME_WRITTEN, json!({ "meetingId": meeting_id }));
    }

    pub fn emit_outcome_failed(&self, meeting_id: &str, error: &str) {
        // The reason the person is shown, in the diagnostics log (no meeting text: this is an error message).
        crate::diag::note("outcome", &format!("write-up failed: {error}"));
        self.host.emit(OUTCOME_FAILED, json!({ "meetingId": meeting_id, "error": error }));
    }
}

/// "Transcribe the rest": appends only the audio the transcript is missing, never touching existing
/// lines or corrections (`api_transcribe_rest`). It needs the speech engines (Whisper / Parakeet,
/// VAD, the audio decoder), which are not in the core, so the host that has them implements this.
/// Implementations emit `retranscription-progress`, `retranscription-complete` (mode `"rest"`) and
/// `retranscription-error`, each with the meeting id, through the `Host`.
pub trait RestTranscriber: Send + Sync {
    fn transcribe_rest<'a>(
        &'a self,
        pool: &'a SqlitePool,
        host: &'a dyn Host,
        meeting_id: &'a str,
    ) -> BoxFuture<'a, Result<(), String>>;
}

pub const RETRANSCRIPTION_ERROR: &str = "retranscription-error";

#[derive(Debug, Serialize, Deserialize)]
pub struct ProcessTranscriptResponse {
    pub message: String,
    pub process_id: String,
}

static SUMMARY_START_LOCK: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));
static LAST_SUMMARY_START: LazyLock<Mutex<Option<DateTime<Utc>>>> = LazyLock::new(|| Mutex::new(None));

fn next_summary_start(now: DateTime<Utc>) -> DateTime<Utc> {
    let mut last = LAST_SUMMARY_START.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let next = match *last {
        Some(previous) if now <= previous => previous + ChronoDuration::nanoseconds(1),
        _ => now,
    };
    *last = Some(next);
    next
}

/// Whether a finished write-up renames the meeting to the model's generated title. On by default (the
/// desktop app's long-standing behaviour); the native app turns it off: a person's own title, or the
/// default "Meeting - <date>", must not change after processing.
static RENAME_MEETING_FROM_OUTCOME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_rename_meeting_from_outcome(enabled: bool) {
    RENAME_MEETING_FROM_OUTCOME.store(enabled, std::sync::atomic::Ordering::SeqCst);
}

struct MeetingFolder {
    folder_path: Option<String>,
}

async fn get_folder_path(pool: &SqlitePool, meeting_id: &str) -> Result<Option<MeetingFolder>, sqlx::Error> {
    let row: Option<Option<String>> = sqlx::query_scalar("SELECT folder_path FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|folder_path| MeetingFolder { folder_path }))
}

/// `MeetingsRepository::update_meeting_name`: the title on the meeting and on its stored chunks.
async fn update_meeting_name(pool: &SqlitePool, meeting_id: &str, new_title: &str) -> Result<bool, sqlx::Error> {
    let mut transaction = pool.begin().await?;
    let updated = sqlx::query("UPDATE meetings SET title = ?, updated_at = ? WHERE id = ?")
        .bind(new_title)
        .bind(Utc::now())
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;
    if updated.rows_affected() == 0 {
        transaction.rollback().await?;
        return Ok(false);
    }
    sqlx::query("UPDATE transcript_chunks SET meeting_name = ? WHERE meeting_id = ?")
        .bind(new_title)
        .bind(meeting_id)
        .execute(&mut *transaction)
        .await?;
    // Dormant: nothing is recorded unless sync is on.
    crate::sync::journal::record_upsert(&mut transaction, crate::sync::journal::ObjectKind::Meeting, &crate::sync::journal::ids::meeting(meeting_id)).await?;
    transaction.commit().await?;
    Ok(true)
}

/// Largest prompt (in tokens) one on-device generation is given on iOS.
#[cfg(target_os = "ios")]
const IOS_BUILTIN_CHUNK_TOKENS: usize = 4096;

static METADATA_CACHE: LazyLock<ModelMetadataCache> =
    LazyLock::new(|| ModelMetadataCache::new(Duration::from_secs(300)));

#[derive(Clone)]
struct RegisteredCancellation {
    started_at: DateTime<Utc>,
    token: CancellationToken,
}

static CANCELLATION_REGISTRY: LazyLock<Arc<Mutex<HashMap<String, RegisteredCancellation>>>> =
    LazyLock::new(|| Arc::new(Mutex::new(HashMap::new())));

/// Strips the first `#` heading line; returns "" if no `#` is found.
fn strip_leading_title(markdown: &str) -> String {
    if let Some(hash_pos) = markdown.find('#') {
        let body_start = markdown[hash_pos..]
            .find('\n')
            .map_or(markdown.len(), |line_end| hash_pos + line_end);
        markdown[body_start..].trim_start().to_string()
    } else {
        String::new()
    }
}

/// Strips the leading H1 (`# Title\n...`) only when the markdown starts with one.
/// No-op on already-stripped values, values starting with `## Subheading`, or values
/// without any heading. Avoids the silent-empty-return case where `strip_leading_title`
/// returns "" for input lacking a leading `#`.
fn strip_title_if_present(markdown: &str) -> String {
    if markdown.trim_start().starts_with("# ") {
        strip_leading_title(markdown)
    } else {
        markdown.to_string()
    }
}

const ENGLISH_CACHE_FIELD: &str = "english_cache";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SummaryCacheSource {
    transcript_fingerprint: String,
    custom_prompt_fingerprint: String,
    template_id: String,
    template_fingerprint: String,
    token_threshold: usize,
    model_provider: String,
    model_name: String,
    ollama_endpoint: Option<String>,
    custom_openai_endpoint: Option<String>,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct EnglishSummaryCache {
    markdown: String,
    source: SummaryCacheSource,
    output_language: Option<String>,
}

pub(crate) fn stable_text_fingerprint(text: &str) -> String {
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    format!("{:016x}:{}", hash, text.len())
}

#[allow(clippy::too_many_arguments)]
fn build_summary_cache_source(
    text: &str,
    custom_prompt: &str,
    template_id: &str,
    template_fingerprint: &str,
    token_threshold: usize,
    model_provider: &str,
    model_name: &str,
    ollama_endpoint: Option<&str>,
    custom_openai_endpoint: Option<&str>,
    max_tokens: Option<u32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
) -> SummaryCacheSource {
    SummaryCacheSource {
        transcript_fingerprint: stable_text_fingerprint(text),
        custom_prompt_fingerprint: stable_text_fingerprint(custom_prompt),
        template_id: template_id.to_string(),
        template_fingerprint: template_fingerprint.to_string(),
        token_threshold,
        model_provider: model_provider.to_string(),
        model_name: model_name.to_string(),
        ollama_endpoint: ollama_endpoint.map(str::to_string),
        custom_openai_endpoint: custom_openai_endpoint.map(str::to_string),
        max_tokens,
        temperature,
        top_p,
    }
}

fn template_cache_fingerprint(template: &Template) -> String {
    let rendered_template = format!(
        "{}\n---SECTION-INSTRUCTIONS---\n{}",
        template.to_markdown_structure(),
        template.to_section_instructions()
    );
    stable_text_fingerprint(&rendered_template)
}

fn normalise_summary_language_for_cache(summary_language: Option<&str>) -> Option<String> {
    language_name_from_code(summary_language?.trim()).map(str::to_string)
}

fn build_summary_result_json(
    final_markdown: &str,
    english_markdown: &str,
    source: SummaryCacheSource,
    output_language: Option<&str>,
    reasoning_stripped: bool,
    normalization_fallback: bool,
) -> Result<serde_json::Value, String> {
    let cleaned_final = clean_llm_markdown_detailed(final_markdown);
    require_visible_markdown("Final summary", &cleaned_final)?;
    let markdown = strip_title_if_present(&cleaned_final.markdown);
    if markdown.trim().is_empty() {
        return Err("Final summary contains no visible content after title removal".to_string());
    }

    let cleaned_english = clean_llm_markdown_detailed(english_markdown);
    require_visible_markdown("English summary", &cleaned_english)?;

    Ok(serde_json::json!({
        "markdown": markdown,
        ENGLISH_CACHE_FIELD: EnglishSummaryCache {
            markdown: cleaned_english.markdown,
            source,
            output_language: normalise_summary_language_for_cache(output_language),
        },
        "reasoning_stripped": reasoning_stripped
            || cleaned_final.reasoning_stripped
            || cleaned_english.reasoning_stripped,
        "normalization_fallback": normalization_fallback,
    }))
}

/// Parses a `summary_processes.result` JSON blob and extracts a cached English
/// summary only when it was produced from exactly the same source inputs and
/// the user is switching to a different non-English target language.
fn extract_cached_english_markdown(
    raw: &str,
    expected_source: &SummaryCacheSource,
    requested_language: Option<&str>,
) -> Result<Option<String>, serde_json::Error> {
    let requested_language = match normalise_summary_language_for_cache(requested_language) {
        Some(language) if language != "English" => language,
        _ => return Ok(None),
    };

    let value: serde_json::Value = serde_json::from_str(raw)?;
    let Some(cache_value) = value.get(ENGLISH_CACHE_FIELD) else {
        return Ok(None);
    };

    let cache: EnglishSummaryCache = match serde_json::from_value(cache_value.clone()) {
        Ok(cache) => cache,
        Err(_) => return Ok(None),
    };

    if cache.source != *expected_source {
        return Ok(None);
    }

    if cache.output_language.as_deref() == Some(requested_language.as_str()) {
        return Ok(None);
    }

    let markdown = cache.markdown.trim();
    if markdown.is_empty() {
        Ok(None)
    } else {
        Ok(Some(cache.markdown))
    }
}

/// Bumped when the shape of what is kept for an unfinished write-up changes; older text is ignored.
const PROGRESS_VERSION: u32 = 1;

/// What an unfinished write-up keeps in `summary_processes.metadata`: the notes of every transcript
/// section that was finished, by key (`llm::processor::notes_key`).
#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredNotes {
    v: u32,
    notes: HashMap<String, String>,
}

/// Keeps the notes of finished transcript sections with the summary process, so a write-up that the
/// phone interrupted (screen locked, app closed) starts again after the last finished section. Cleared
/// when the outcome is written or cancelled; an attempt that failed keeps it for the next try.
struct StoredProgress {
    env: OutcomeEnv,
    pool: SqlitePool,
    meeting_id: String,
    started_at: DateTime<Utc>,
    notes: Mutex<HashMap<String, String>>,
}

impl StoredProgress {
    async fn load(env: OutcomeEnv, pool: SqlitePool, meeting_id: String, started_at: DateTime<Utc>) -> Self {
        let notes = match SummaryProcessesRepository::load_progress(&pool, &meeting_id).await {
            Ok(Some(raw)) => serde_json::from_str::<StoredNotes>(&raw)
                .ok()
                .filter(|stored| stored.v == PROGRESS_VERSION)
                .map(|stored| stored.notes)
                .unwrap_or_default(),
            Ok(None) => HashMap::new(),
            Err(error) => {
                warn!("Could not read the saved write-up progress for {}: {}", meeting_id, error);
                HashMap::new()
            }
        };
        if !notes.is_empty() {
            info!("Write-up of {} continues with {} saved transcript sections", meeting_id, notes.len());
        }
        StoredProgress { env, pool, meeting_id, started_at, notes: Mutex::new(notes) }
    }
}

impl SummaryProgress for StoredProgress {
    fn saved_notes(&self, key: &str) -> Option<String> {
        self.notes.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(key).cloned()
    }

    fn save_notes<'a>(&'a self, key: &'a str, notes: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let json = {
                let mut kept = self.notes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                kept.insert(key.to_string(), notes.to_string());
                serde_json::to_string(&StoredNotes { v: PROGRESS_VERSION, notes: kept.clone() })
            };
            match json {
                Ok(json) => {
                    if let Err(error) =
                        SummaryProcessesRepository::save_progress(&self.pool, &self.meeting_id, self.started_at, &json).await
                    {
                        warn!("Could not save the write-up progress for {}: {}", self.meeting_id, error);
                    }
                }
                Err(error) => warn!("Could not encode the write-up progress for {}: {}", self.meeting_id, error),
            }
        })
    }

    fn waiting(&self, waiting: bool) {
        self.env.host.emit(OUTCOME_WAITING, json!({ "meetingId": self.meeting_id, "waiting": waiting }));
    }
}

/// Summary service - handles all summary generation logic
pub struct SummaryService;

impl SummaryService {
    /// Registers a new cancellation token for a meeting.
    pub fn register_cancellation_token(
        meeting_id: &str,
        started_at: DateTime<Utc>,
    ) -> CancellationToken {
        let token = CancellationToken::new();
        let mut registry = CANCELLATION_REGISTRY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = registry.insert(
            meeting_id.to_string(),
            RegisteredCancellation {
                started_at,
                token: token.clone(),
            },
        ) {
            previous.token.cancel();
        }
        info!("Registered cancellation token for meeting: {}", meeting_id);
        token
    }

    /// Cancels only the active generation identified by `started_at`.
    pub fn cancel_summary(meeting_id: &str, started_at: DateTime<Utc>) -> bool {
        let registry = CANCELLATION_REGISTRY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(entry) = registry.get(meeting_id).filter(|entry| entry.started_at == started_at)
        {
            info!("Cancelling summary generation for meeting: {}", meeting_id);
            entry.token.cancel();
            true
        } else {
            warn!("No active summary generation found for meeting: {}", meeting_id);
            false
        }
    }

    /// Cleans up only the matching generation token after processing completes.
    pub fn cleanup_cancellation_token(meeting_id: &str, started_at: DateTime<Utc>) {
        let mut registry = CANCELLATION_REGISTRY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if registry
            .get(meeting_id)
            .is_some_and(|entry| entry.started_at == started_at)
        {
            registry.remove(meeting_id);
            info!("Cleaned up cancellation token for meeting: {}", meeting_id);
        }
    }

    async fn read_detected_summary_language(
        pool: &SqlitePool,
        meeting_id: &str,
    ) -> Option<String> {
        let meeting = match get_folder_path(pool, meeting_id).await {
            Ok(Some(meeting)) => meeting,
            Ok(None) => {
                warn!("Meeting not found while reading detected summary language: {}", meeting_id);
                return None;
            }
            Err(e) => {
                warn!(
                    "Failed to read meeting metadata for detected summary language (meeting_id={}): {}",
                    meeting_id, e
                );
                return None;
            }
        };

        let Some(folder_path) = meeting.folder_path.filter(|p| !p.trim().is_empty()) else {
            return None;
        };

        match read_detected_summary_language_from_metadata(Path::new(&folder_path)) {
            Ok(language) => language,
            Err(e) => {
                warn!(
                    "Failed to read detected summary language metadata for meeting_id={}: {}",
                    meeting_id, e
                );
                None
            }
        }
    }

    fn detect_summary_language_from_text(text: &str) -> Option<String> {
        let transcript_texts = [text.to_string()];
        let detection = detect_summary_language(&transcript_texts);
        match &detection.language {
            Some(language) => {
                info!("Detected transcript summary language for normalization: {}", language);
            }
            None => {
                info!(
                    "Transcript summary language unknown for normalization: {:?}",
                    detection.reason
                );
            }
        }
        detection.language
    }

    /// Processes transcript in the background and generates summary
    ///
    /// This function is designed to be spawned as an async task and does not block
    /// the main thread. It updates the database with progress and results.
    ///
    /// # Arguments
    /// * `env` - What the host provides: events, the app data directory, the built-in model, hooks
    /// * `pool` - SQLx connection pool
    /// * `meeting_id` - Unique identifier for the meeting
    /// * `text` - Full transcript text
    /// * `model_provider` - LLM provider name (e.g., "ollama", "openai")
    /// * `model_name` - Specific model (e.g., "gpt-4", "llama3.2:latest")
    /// * `custom_prompt` - Optional user-provided context
    /// * `template_id` - Template identifier (e.g., "daily_standup", "standard_meeting")
    pub async fn process_transcript_background(
        env: OutcomeEnv,
        pool: SqlitePool,
        meeting_id: String,
        started_at: DateTime<Utc>,
        cancellation_token: CancellationToken,
        text: String,
        model_provider: String,
        model_name: String,
        custom_prompt: String,
        template_id: String,
        summary_language: Option<String>,
    ) {
        let start_time = Instant::now();
        info!(
            "Starting background processing for meeting_id: {}",
            meeting_id
        );

        // Parse provider
        let provider = match LLMProvider::from_str(&model_provider) {
            Ok(p) => p,
            Err(e) => {
                Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &e).await;
                return;
            }
        };

        // Validate and setup api_key, Flexible for Ollama, BuiltInAI, and CustomOpenAI
        let api_key = if provider == LLMProvider::Ollama || provider == LLMProvider::BuiltInAI || provider == LLMProvider::CustomOpenAI {
            // These providers don't require API keys from the standard database column
            String::new()
        } else {
            match config::get_api_key(&pool, &model_provider).await {
                Ok(Some(key)) if !key.is_empty() => key,
                Ok(None) | Ok(Some(_)) => {
                    let err_msg = format!("API key not found for {}", &model_provider);
                    Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &err_msg).await;
                    return;
                }
                Err(e) => {
                    let err_msg = format!("Failed to retrieve API key for {}: {}", &model_provider, e);
                    Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &err_msg).await;
                    return;
                }
            }
        };

        // Get Ollama endpoint if provider is Ollama
        let ollama_endpoint = if provider == LLMProvider::Ollama {
            match config::get_model_config(&pool).await {
                Ok(Some(config)) => config.ollama_endpoint,
                Ok(None) => None,
                Err(e) => {
                    info!("Failed to retrieve Ollama endpoint: {}, using default", e);
                    None
                }
            }
        } else {
            None
        };

        // Get CustomOpenAI config if provider is CustomOpenAI
        let (custom_openai_endpoint, custom_openai_api_key, custom_openai_max_tokens, custom_openai_temperature, custom_openai_top_p) =
            if provider == LLMProvider::CustomOpenAI {
                match config::get_custom_openai_config(&pool).await {
                    Ok(Some(config)) => {
                        info!("✓ Using custom OpenAI endpoint: {}", config.endpoint);
                        (
                            Some(config.endpoint),
                            config.api_key,
                            config.max_tokens.map(|t| t as u32),
                            config.temperature,
                            config.top_p,
                        )
                    }
                    Ok(None) => {
                        let err_msg = "Custom OpenAI provider selected but no configuration found";
                        Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, err_msg).await;
                        return;
                    }
                    Err(e) => {
                        let err_msg = format!("Failed to retrieve custom OpenAI config: {}", e);
                        Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &err_msg).await;
                        return;
                    }
                }
            } else {
                (None, None, None, None, None)
            };

        // For CustomOpenAI, use its API key (if any) instead of the empty string
        let final_api_key = if provider == LLMProvider::CustomOpenAI {
            custom_openai_api_key.unwrap_or_default()
        } else {
            api_key
        };

        // Dynamically fetch context size based on provider and model
        let token_threshold = if provider == LLMProvider::Ollama {
            match METADATA_CACHE.get_or_fetch(&model_name, ollama_endpoint.as_deref()).await {
                Ok(metadata) => {
                    // Reserve 300 tokens for prompt overhead
                    let optimal = metadata.context_size.saturating_sub(300);
                    info!(
                        "✓ Using dynamic context for {}: {} tokens (chunk size: {})",
                        model_name, metadata.context_size, optimal
                    );
                    optimal
                }
                Err(e) => {
                    warn!(
                        "Failed to fetch context for {}: {}. Using default 4000",
                        model_name, e
                    );
                    4000  // Fallback to safe default
                }
            }
        } else if provider == LLMProvider::BuiltInAI {
            // Get model's context size from registry
            let model = crate::llm::builtin_models::get_model_by_name(&model_name)
                .ok_or_else(|| format!("Unknown model: {}", model_name));

            match model {
                Ok(model_def) => {
                    // Reserve 300 tokens for prompt overhead
                    let optimal = model_def.context_size.saturating_sub(300) as usize;
                    // On a phone the model runs in the app's own process: a 30k-token prompt means
                    // tokenizing and prefilling it against the jetsam limit (iPhone 13 logs: the
                    // process was killed for memory with the tokenizer running). Longer
                    // transcripts go through the chunk-and-combine path instead.
                    #[cfg(target_os = "ios")]
                    let optimal = optimal.min(IOS_BUILTIN_CHUNK_TOKENS);
                    info!(
                        "✓ Using BuiltInAI context size: {} tokens (chunk size: {})",
                        model_def.context_size, optimal
                    );
                    optimal
                }
                Err(e) => {
                    warn!("{}, using default 2048", e);
                    1748  // 2048 - 300 for overhead
                }
            }
        } else {
            // Cloud providers (OpenAI, Claude, Groq, CustomOpenAI) handle large contexts automatically
            100000  // Effectively unlimited for single-pass processing
        };


        if let Some(code) = &summary_language {
            info!("📝 Summary language preference: {}", code);
        }

        let detected_summary_language =
            Self::read_detected_summary_language(&pool, &meeting_id)
                .await
                .or_else(|| Self::detect_summary_language_from_text(&text));

        if let Some(code) = &detected_summary_language {
            info!("📝 Detected transcript summary language: {}", code);
        }

        let template = match templates::get_template(&template_id) {
            Ok(template) => template,
            Err(e) => {
                let err_msg = format!("Failed to load template '{}': {}", template_id, e);
                Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &err_msg).await;
                return;
            }
        };
        let template_fingerprint = template_cache_fingerprint(&template);

        let cache_source = build_summary_cache_source(
            &text,
            &custom_prompt,
            &template_id,
            &template_fingerprint,
            token_threshold,
            &model_provider,
            &model_name,
            ollama_endpoint.as_deref(),
            custom_openai_endpoint.as_deref(),
            custom_openai_max_tokens,
            custom_openai_temperature,
            custom_openai_top_p,
        );

        let cached_english = match SummaryProcessesRepository::get_summary_data(&pool, &meeting_id).await {
            Err(e) => {
                warn!(
                    "Failed to load prior summary row for cache lookup (meeting_id={}): {}. Falling back to full pass-1 generation.",
                    meeting_id, e
                );
                None
            }
            Ok(None) => None,
            Ok(Some(process)) => process.result.and_then(|raw| {
                match extract_cached_english_markdown(
                    &raw,
                    &cache_source,
                    summary_language.as_deref(),
                ) {
                    Ok(opt) => opt,
                    Err(e) => {
                        warn!(
                            "Cached summary result for meeting_id={} is not valid JSON ({}); ignoring cache.",
                            meeting_id, e
                        );
                        None
                    }
                }
            }),
        };

        // Nearly every line doubted by the engine: a summary would be invented from noise.
        if let Some(message) = Self::garbled_transcript_message(&pool, &meeting_id).await {
            Self::fail_and_cleanup(&env, &pool, &meeting_id, started_at, &message).await;
            return;
        }

        let progress = StoredProgress::load(env.clone(), pool.clone(), meeting_id.clone(), started_at).await;
        let progress: &dyn SummaryProgress = &progress;
        let client = reqwest::Client::new();
        let result = generate_meeting_summary(
            &client,
            &provider,
            &model_name,
            &final_api_key,
            &text,
            &custom_prompt,
            &template_id,
            &template,
            token_threshold,
            ollama_endpoint.as_deref(),
            custom_openai_endpoint.as_deref(),
            custom_openai_max_tokens,
            custom_openai_temperature,
            custom_openai_top_p,
            env.builtin.as_deref(),
            Some(&cancellation_token),
            summary_language.as_deref(),
            detected_summary_language.as_deref(),
            cached_english.as_deref(),
            Some(progress),
        )
        .await;

        let duration = start_time.elapsed().as_secs_f64();

        match result {
            Ok(generated) => {
                info!(
                    "✓ Successfully processed {} chunks for meeting_id: {}. Duration: {:.2}s",
                    generated.successful_chunk_count, meeting_id, duration
                );
                // A time the model wrote that no transcript line has would send the person to the wrong place.
                let (final_markdown, removed) =
                    crate::llm::traceable::remove_unknown_timestamps(&generated.final_markdown, &text);
                let (english_markdown, _) =
                    crate::llm::traceable::remove_unknown_timestamps(&generated.english_markdown, &text);
                if removed > 0 {
                    info!("Took {} time(s) out of the outcome for meeting_id {}: no transcript line has them", removed, meeting_id);
                }
                let generated = crate::llm::processor::GeneratedMeetingSummary { final_markdown, english_markdown, ..generated };
                let result_json = match build_summary_result_json(
                    &generated.final_markdown,
                    &generated.english_markdown,
                    cache_source,
                    summary_language.as_deref(),
                    generated.reasoning_stripped,
                    generated.normalization_fallback,
                ) {
                    Ok(result) => result,
                    Err(error) => {
                        Self::update_process_failed(&env, &pool, &meeting_id, started_at, &error).await;
                        Self::cleanup_cancellation_token(&meeting_id, started_at);
                        return;
                    }
                };

                match SummaryProcessesRepository::update_process_completed(
                    &pool,
                    &meeting_id,
                    started_at,
                    result_json,
                    generated.successful_chunk_count,
                    duration,
                )
                .await
                {
                    Ok(true) => {
                        if let Some(name) = extract_meeting_name_from_markdown(&generated.final_markdown)
                            .filter(|name| !name.is_empty())
                            .filter(|_| RENAME_MEETING_FROM_OUTCOME.load(std::sync::atomic::Ordering::SeqCst))
                        {
                            if let Err(error) =
                                update_meeting_name(&pool, &meeting_id, &name)
                                    .await
                            {
                                error!("Failed to update meeting name for {}: {}", meeting_id, error);
                            }
                        }
                        info!("Summary saved successfully for meeting_id: {}", meeting_id);
                        // New text nobody has read: a Reviewed mark on the old text no longer holds.
                        if let Err(error) = crate::professional::clear_reviewed(&pool, &meeting_id).await {
                            warn!("Could not reset the review mark for {}: {}", meeting_id, error);
                        }
                        // The Home row and the Session tag say "ON DEVICE" from this.
                        if let Err(error) =
                            crate::timeline::record_processed_on(&pool, &meeting_id, crate::timeline::ProcessedOn::Device).await
                        {
                            warn!("Could not record where the outcome for {} was written: {}", meeting_id, error);
                        }
                        // Host work that belongs to a written outcome (markdown export, tag-rule
                        // auto-send, the "outcome ready" notification), then prompt the open
                        // screens; they also poll, this just makes it immediate.
                        env.hooks.outcome_written(&pool, &meeting_id).await;
                        env.emit_outcome_written(&meeting_id);
                    }
                    Ok(false) => warn!("Skipped stale summary completion for meeting_id: {}", meeting_id),
                    Err(error) => error!(
                        "Failed to save completed process for {}: {}",
                        meeting_id, error
                    ),
                }
            }
            Err(error) if cancellation_token.is_cancelled() => {
                match SummaryProcessesRepository::update_process_cancelled(
                    &pool,
                    &meeting_id,
                    started_at,
                )
                .await
                {
                    Ok(false) => warn!("Skipped stale summary cancellation for meeting_id: {}", meeting_id),
                    Ok(true) => {
                        info!("Summary generation was cancelled for meeting_id: {}", meeting_id);
                        env.emit_outcome_failed(&meeting_id, &error);
                    }
                    Err(db_error) => error!(
                        "Failed to update DB status to cancelled for {}: {}",
                        meeting_id, db_error
                    ),
                }
            }
            Err(error) => {
                Self::update_process_failed(&env, &pool, &meeting_id, started_at, &error).await;
            }
        }
        Self::cleanup_cancellation_token(&meeting_id, started_at);
    }

    /// Updates the summary process status to failed with error message
    /// Why no write-up is made, when the engine was unsure of nearly every line.
    async fn garbled_transcript_message(pool: &SqlitePool, meeting_id: &str) -> Option<String> {
        let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_one(pool)
            .await
            .ok()?;
        let low = crate::database::repositories::transcript_confidence::for_meeting(pool, meeting_id)
            .await
            .ok()?
            .values()
            .filter(|c| c.confidence.is_some_and(|v| v < crate::sessions::confidence::LOW_CONFIDENCE_BELOW))
            .count();
        crate::llm::processor::transcript_too_garbled(total as usize, low).then(|| {
            "most of the audio could not be made out, so a summary would be guesswork. Check the transcript, or record again closer to the speaker".to_string()
        })
    }

    async fn fail_and_cleanup(
        env: &OutcomeEnv,
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
        error_msg: &str,
    ) {
        Self::update_process_failed(env, pool, meeting_id, started_at, error_msg).await;
        Self::cleanup_cancellation_token(meeting_id, started_at);
    }

    async fn update_process_failed(
        env: &OutcomeEnv,
        pool: &SqlitePool,
        meeting_id: &str,
        started_at: DateTime<Utc>,
        error_msg: &str,
    ) {
        error!(
            "Processing failed for meeting_id {}: {}",
            meeting_id, error_msg
        );
        match SummaryProcessesRepository::update_process_failed(
            pool,
            meeting_id,
            started_at,
            error_msg,
        )
        .await
        {
            Ok(false) => warn!("Skipped stale summary failure for meeting_id: {}", meeting_id),
            Ok(true) => env.emit_outcome_failed(meeting_id, error_msg),
            Err(e) => error!(
                "Failed to update DB status to failed for {}: {}",
                meeting_id, e
            ),
        }
    }


}


/// Starts writing a meeting's summary in the background and returns at once with the process id
/// (`api_process_transcript`). Progress is the summary process row; completion and failure are
/// the `outcome-written` / `outcome-failed` events.
#[allow(clippy::too_many_arguments)]
pub async fn process_transcript(
    env: OutcomeEnv,
    pool: SqlitePool,
    text: String,
    model: String,
    model_name: String,
    meeting_id: Option<String>,
    chunk_size: Option<i32>,
    overlap: Option<i32>,
    custom_prompt: Option<String>,
    template_id: Option<String>,
    summary_language: Option<String>,
) -> Result<ProcessTranscriptResponse, String> {
    let m_id = meeting_id.unwrap_or_else(|| format!("meeting-{}", uuid::Uuid::new_v4()));
    info!("process_transcript called for meeting_id: {}, model: {}", &m_id, &model);

    let final_prompt = custom_prompt.unwrap_or_default();
    let final_template_id = template_id.unwrap_or_else(|| "daily_standup".to_string());

    // Normalise empty / whitespace-only to None so "" and null behave identically
    let summary_language = summary_language.and_then(|s| {
        let t = s.trim();
        if t.is_empty() { None } else { Some(t.to_string()) }
    });

    // ponytail: summary starts are rare; use per-meeting locks only if start contention is measured.
    let _start_guard = SUMMARY_START_LOCK.lock().await;
    let started_at = next_summary_start(Utc::now());
    SummaryProcessesRepository::create_or_reset_process(&pool, &m_id, started_at)
        .await
        .map_err(|e| format!("Failed to initialize process: {}", e))?;

    let chunk_size = chunk_size.unwrap_or(40000);
    let overlap = overlap.unwrap_or(1000);
    if let Err(error) =
        TranscriptChunksRepository::save_transcript_data(&pool, &m_id, &text, &model, &model_name, chunk_size, overlap).await
    {
        let message = format!("Failed to save transcript data: {}", error);
        let _ = SummaryProcessesRepository::update_process_failed(&pool, &m_id, started_at, &message).await;
        return Err(message);
    }

    let cancellation_token = SummaryService::register_cancellation_token(&m_id, started_at);
    let meeting_id_clone = m_id.clone();
    tokio::spawn(async move {
        SummaryService::process_transcript_background(
            env,
            pool,
            meeting_id_clone,
            started_at,
            cancellation_token,
            text,
            model,
            model_name,
            final_prompt,
            final_template_id,
            summary_language,
        )
        .await;
    });

    info!("Background task spawned for meeting_id: {}", &m_id);
    Ok(ProcessTranscriptResponse {
        message: "Summary generation started".to_string(),
        process_id: started_at.to_rfc3339_opts(SecondsFormat::Nanos, true),
    })
}

fn stamp(t: f64) -> String {
    let secs = t.max(0.0).floor() as u64;
    format!("[{:02}:{:02}]", secs / 60, secs % 60)
}

#[derive(sqlx::FromRow)]
struct InputLine {
    t: Option<f64>,
    text: String,
    speaker: Option<String>,
}

/// The summary model's input for a meeting: `[mm:ss] Speaker: text` per line (the same shape the
/// desktop summary flow sends), corrections applied, then the notes typed during the meeting so
/// the outcome merges them.
pub async fn outcome_input_text(pool: &SqlitePool, meeting_id: &str) -> Result<String, String> {
    let lines = sqlx::query_as::<_, InputLine>(
        "SELECT t.audio_start_time AS t,
                COALESCE(e.text, t.transcript) AS text,
                s.display_name AS speaker
         FROM transcripts t
         LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
         LEFT JOIN speakers s ON s.id = COALESCE(e.speaker_id, t.speaker_id)
         WHERE t.meeting_id = ?
         ORDER BY t.audio_start_time ASC, t.rowid ASC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to load transcript: {}", e))?;

    let mut text: Vec<String> = lines
        .iter()
        .map(|l| {
            let when = l.t.map(stamp).unwrap_or_default();
            match &l.speaker {
                Some(name) => format!("{} {}: {}", when, name, l.text),
                None => format!("{} {}", when, l.text),
            }
        })
        .collect();

    let extras = RecordingExtrasRepository::load(pool, meeting_id)
        .await
        .map_err(|e| format!("Failed to load notes: {}", e))?;
    if !extras.notes.is_empty() {
        text.push(String::new());
        text.push("Notes typed during the meeting:".to_string());
        text.extend(extras.notes.iter().map(|n| format!("{} {}", stamp(n.t), n.text)));
    }
    Ok(text.join("\n"))
}

/// The non-English language an outcome with no chosen language is written in (`meetings.transcription_language`,
/// "da"). `None` when it is unknown or English, which keeps the old behaviour (the model follows the transcript).
///
/// One code is that language. Several ("da,en": auto-detect heard a mix) is common for a caseworker's Danish
/// meeting with English words in it, so the main language decides: the one with the most letters across the
/// transcript lines, judged only between the languages heard (`main_language_among`). Written in English when
/// English is the main language, or when nothing settles it.
fn main_non_english_language(stored: Option<&str>, lines: &[String]) -> Option<String> {
    let codes: Vec<String> = stored?.split(',').map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty()).collect();
    let main = match codes.as_slice() {
        [] => return None,
        [only] => only.clone(),
        _ => main_language_among(lines, &codes)?,
    };
    language_name_from_code(&main).filter(|name| *name != "English").map(|_| main)
}

async fn transcribed_language(pool: &SqlitePool, meeting_id: &str) -> Option<String> {
    let stored: Option<String> = sqlx::query_scalar("SELECT transcription_language FROM meetings WHERE id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .flatten();
    // The lines are only read when the speech engine heard more than one language.
    let lines: Vec<String> = if stored.as_deref().is_some_and(|s| s.contains(',')) {
        sqlx::query_scalar(
            "SELECT COALESCE(e.text, t.transcript)
             FROM transcripts t
             LEFT JOIN transcript_edits e ON e.line_id = t.id AND e.meeting_id = t.meeting_id
             WHERE t.meeting_id = ?
             ORDER BY t.audio_start_time ASC, t.rowid ASC",
        )
        .bind(meeting_id)
        .fetch_all(pool)
        .await
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    main_non_english_language(stored.as_deref(), &lines)
}

/// Writes (or rewrites) a meeting's outcome with the configured summary model, in the background
/// (`api_write_outcome`): Processing calls this right after a recording is saved. Progress is the
/// summary status; completion fires `outcome-written`, failure `outcome-failed`.
///
/// `summary_language` is the meeting's override or detected transcript language, resolved by the
/// caller; `None` lets the model follow the transcript.
pub async fn write_outcome(
    env: OutcomeEnv,
    pool: SqlitePool,
    meeting_id: String,
    summary_language: Option<String>,
) -> Result<ProcessTranscriptResponse, String> {
    // Skjald Cloud writes the outcome together with the transcript. The Processing screen asks
    // for one right after, which must not replace it with a local rewrite (or fail for someone
    // with no local model). Only a fresh one is left alone: "Write it up again" later still runs.
    if let Ok(Some(existing)) = SummaryProcessesRepository::get_summary_data(&pool, &meeting_id).await {
        if existing.status.eq_ignore_ascii_case("completed")
            && crate::cloud::run::cloud_outcome_is_fresh(existing.result.as_deref(), existing.updated_at, Utc::now())
        {
            return Ok(ProcessTranscriptResponse {
                message: "The outcome was written by Skjald Cloud".to_string(),
                process_id: meeting_id,
            });
        }
    }
    // Skjald Cloud: a take that was only recorded has no transcript yet; the cloud job writes
    // both. A meeting that has a transcript is written again from its text by the service
    // (`POST /v1/outcomes`), or with the model on this device when Cloud is not connected.
    let cloud = crate::cloud::run::processor_for_meeting(&pool, &meeting_id).await.is_some();
    let route = {
        use crate::cloud::jobs as cj;
        let in_flight = cj::is_in_flight(&meeting_id);
        // A job the service already holds (a locked phone, a closed app) is settled by resume, not repeated.
        let pending = cj::pending::has_sent_job(&pool, &meeting_id).await;
        let (lines,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM transcripts WHERE meeting_id = ?")
            .bind(&meeting_id)
            .fetch_one(&pool)
            .await
            .map_err(|e| format!("Failed to read the transcript: {}", e))?;
        let has_audio = cloud && !in_flight && lines == 0 && {
            crate::partial::load_coverage(&pool, &meeting_id).await?.audio_duration.is_some()
        };
        cj::route_write(in_flight, pending, cloud, lines, has_audio)
    };
    {
        use crate::cloud::jobs as cj;
        let job_env = cj::JobEnv::new(env.clone());
        match route {
            cj::WriteRoute::AlreadyRunning => {
                return Ok(ProcessTranscriptResponse {
                    message: "Skjald Cloud is writing the outcome".to_string(),
                    process_id: meeting_id,
                });
            }
            cj::WriteRoute::CloudJob => {
                cj::start_job(&job_env, &pool, &meeting_id, summary_language, None).await?;
                return Ok(ProcessTranscriptResponse {
                    message: "Skjald Cloud is transcribing and writing the outcome".to_string(),
                    process_id: meeting_id,
                });
            }
            cj::WriteRoute::CloudRewrite => {
                cj::rewrite_outcome(&job_env, &pool, &meeting_id, summary_language, None).await?;
                return Ok(ProcessTranscriptResponse {
                    message: "Skjald Cloud is writing the outcome again".to_string(),
                    process_id: meeting_id,
                });
            }
            cj::WriteRoute::Local => {}
        }
    }
    let text = outcome_input_text(&pool, &meeting_id).await?;
    if text.trim().is_empty() {
        return Err("There is no transcript to write an outcome from yet".to_string());
    }
    let cfg = config::get_model_config(&pool)
        .await
        .map_err(|e| format!("Failed to load the summary model setting: {}", e))?
        .ok_or_else(|| "No summary model is set up. Open Settings to choose one.".to_string())?;
    // The on-device model runs on the GPU, which iOS refuses to a backgrounded app: an import or
    // a Watch session finishing while away waits here until the app is in front.
    // Not forever: the startup resume loop writes outcomes one after another, and a wait that never
    // ends would hold back every one behind it. The outcome is left for the next time the app is
    // in front.
    if cfg!(target_os = "ios") && cfg.provider == "builtin-ai" {
        let waited = tokio::time::timeout(
            std::time::Duration::from_secs(10 * 60),
            crate::foreground::wait_for_foreground_named(&std::sync::atomic::AtomicBool::new(false), None, "Writing the outcome"),
        )
        .await;
        if waited.is_err() {
            return Err("The outcome is written while Skjald is open on screen. Open the app to finish it.".to_string());
        }
    }
    let template = outcome_template_for(&cfg.provider, &cfg.model);
    // The phone passes no language ("Auto"). Without one, a Danish take would be written in English,
    // so follow what the speech engine reported for this meeting.
    let summary_language = match summary_language.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(_) => summary_language,
        None => transcribed_language(&pool, &meeting_id).await,
    };
    // The saved words and the names of the people in the meeting go to the model as spelling hints, so a
    // name the person corrected once is written right in the next meeting's outcome too. Only a model
    // that stays on this device gets them: a saved word that is not in this meeting never leaves it.
    let writeup_hint = writeup_spelling_hint(&pool, &meeting_id, &cfg).await;
    process_transcript(
        env,
        pool,
        text,
        cfg.provider,
        cfg.model,
        Some(meeting_id),
        None,
        None,
        writeup_hint,
        Some(template.to_string()),
        summary_language,
    )
    .await
}

/// The spelling hint for a meeting's write-up: the saved words and the calendar attendees, or `None` when
/// there are neither (the write-up is then exactly what it was before). Always `None` when the summary
/// provider sends text off the device (Claude, OpenRouter, a remote server): the words and names stay here.
async fn writeup_spelling_hint(pool: &SqlitePool, meeting_id: &str, cfg: &config::ModelConfig) -> Option<String> {
    if config::provider_leaves_device(&cfg.provider, cfg.ollama_endpoint.as_deref()) {
        return None;
    }
    let saved = crate::dictionary::prompt_words(pool).await;
    let event_text = crate::dictionary::event_text(pool, meeting_id).await;
    let attendees = match crate::database::repositories::recording_extras::CalendarEventLink::load(pool, meeting_id).await {
        Ok(Some(link)) => link.attendees,
        _ => Vec::new(),
    };
    crate::dictionary::compose_writeup_hint(&saved, &attendees, &event_text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_single_non_english_transcribed_language_is_used_for_the_outcome() {
        assert_eq!(main_non_english_language(Some("da"), &[]), Some("da".to_string()));
        assert_eq!(main_non_english_language(Some(" DA "), &[]), Some("da".to_string()));
        // English, nothing stored and an unknown code keep the old behaviour.
        assert_eq!(main_non_english_language(Some("en"), &[]), None);
        assert_eq!(main_non_english_language(Some(""), &[]), None);
        assert_eq!(main_non_english_language(None, &[]), None);
        assert_eq!(main_non_english_language(Some("xx"), &[]), None);
    }

    #[test]
    fn a_danish_meeting_with_english_words_is_written_up_in_danish() {
        let transcript = lines(&[
            "Vi skal have kigget på sagen om børnehaven inden fredag, så borgeren får svar i tide.",
            "Jeg har talt med kollegaen i visitationen, og han mener at vi kan tage det på næste møde.",
            "Okay, so let's move on to the next point on the agenda.",
        ]);
        // Stored as heard: English first or last, the main language decides, not the order.
        assert_eq!(main_non_english_language(Some("da,en"), &transcript), Some("da".to_string()));
        assert_eq!(main_non_english_language(Some("en,da"), &transcript), Some("da".to_string()));
    }

    #[test]
    fn a_mixed_meeting_that_is_mainly_english_or_undecided_keeps_the_old_behaviour() {
        let english = lines(&[
            "The team reviewed the roadmap, discussed release blockers, and agreed on the next engineering milestones.",
            "We also talked about how the customer feedback should reach the people who plan the next release.",
            "Jeg tror det er en god idé at vi starter allerede i morgen.",
        ]);
        assert_eq!(main_non_english_language(Some("da,en"), &english), None);
        // No usable transcript lines, or only lines too short to tell apart.
        assert_eq!(main_non_english_language(Some("da,en"), &[]), None);
        assert_eq!(main_non_english_language(Some("da,en"), &lines(&["ok", "ja"])), None);
    }

    #[test]
    fn small_on_device_models_get_the_short_template_and_the_rest_the_full_one() {
        assert_eq!(outcome_template_for("builtin-ai", "gemma3:1b"), OUTCOME_TEMPLATE_COMPACT);
        assert_eq!(outcome_template_for("builtin-ai", "qwen3.5:2b"), OUTCOME_TEMPLATE_COMPACT);
        assert_eq!(outcome_template_for("builtin-ai", "qwen3.5:4b"), OUTCOME_TEMPLATE);
        assert_eq!(outcome_template_for("builtin-ai", "gemma3:4b"), OUTCOME_TEMPLATE);
        assert_eq!(outcome_template_for("builtin-ai", "no-such-model"), OUTCOME_TEMPLATE);
        // A cloud model with a small-looking name is still a cloud model.
        assert_eq!(outcome_template_for("openrouter", "gemma3:1b"), OUTCOME_TEMPLATE);
    }

    #[test]
    fn the_short_template_loads_and_asks_for_a_to_do_list() {
        let t = crate::llm::templates::get_template(OUTCOME_TEMPLATE_COMPACT).expect("compact template loads");
        let instructions = t.to_section_instructions();
        assert!(instructions.contains("To do"));
        assert!(!instructions.to_lowercase().contains("timestamp"), "no timestamps asked of a small model");
    }

    #[test]
    fn stale_cleanup_keeps_the_replacement_cancellation_token() {
        let meeting_id = format!("summary-test-{}", uuid::Uuid::new_v4());
        let first_started_at = Utc::now();
        let second_started_at = first_started_at + chrono::Duration::nanoseconds(1);
        let first = SummaryService::register_cancellation_token(&meeting_id, first_started_at);
        let second = SummaryService::register_cancellation_token(&meeting_id, second_started_at);

        assert!(first.is_cancelled());
        SummaryService::cleanup_cancellation_token(&meeting_id, first_started_at);
        assert!(SummaryService::cancel_summary(&meeting_id, second_started_at));
        assert!(second.is_cancelled());
        SummaryService::cleanup_cancellation_token(&meeting_id, second_started_at);
    }

    #[test]
    fn summary_start_tokens_are_monotonic_with_identical_clock_inputs() {
        let first = next_summary_start(Utc::now());
        assert_eq!(next_summary_start(first), first + chrono::Duration::nanoseconds(1));
    }

    #[test]
    fn test_strip_leading_title_with_body() {
        let input = "# Meeting Title\nThis is the body.\nMore content.";
        let result = strip_leading_title(input);
        assert_eq!(result, "This is the body.\nMore content.");
    }

    #[test]
    fn test_strip_leading_title_only() {
        let input = "# Meeting Title";
        let result = strip_leading_title(input);
        assert_eq!(result, "");
    }

    #[test]
    fn test_strip_leading_title_no_heading() {
        let input = "No heading here.\nJust body.";
        let result = strip_leading_title(input);
        assert_eq!(result, "");
    }

    #[test]
    fn test_strip_leading_title_multiline_body() {
        let input = "# Title\n## Subheading\nParagraph 1\n\nParagraph 2";
        let result = strip_leading_title(input);
        assert_eq!(result, "## Subheading\nParagraph 1\n\nParagraph 2");
    }

    #[test]
    fn test_strip_leading_title_empty_after_heading() {
        let input = "# Title\n";
        let result = strip_leading_title(input);
        assert_eq!(result, "");
    }

    #[test]
    fn test_strip_leading_title_whitespace_after_heading() {
        let input = "# Title\n   \n Body with leading spaces";
        let result = strip_leading_title(input);
        assert_eq!(result, "Body with leading spaces");
    }

    #[test]
    fn test_strip_title_if_present_preserves_already_stripped() {
        assert_eq!(strip_title_if_present("## Action Items\nfoo"), "## Action Items\nfoo");
    }

    #[test]
    fn test_strip_title_if_present_strips_leading_h1() {
        assert_eq!(strip_title_if_present("# Meeting Title\n## Action Items\nfoo"), "## Action Items\nfoo");
    }

    #[test]
    fn test_strip_title_if_present_no_heading_preserved() {
        // Distinct from strip_leading_title which returns "" — this preserves input.
        assert_eq!(strip_title_if_present("Just body text"), "Just body text");
    }

    #[test]
    fn test_strip_title_if_present_hash_no_space_preserved() {
        // `#NoSpace` is not a markdown H1 — preserve.
        assert_eq!(strip_title_if_present("#NoSpace\nbody"), "#NoSpace\nbody");
    }

    #[test]
    fn test_strip_title_if_present_mid_document_h1_preserved() {
        // H1 after body content must NOT be stripped — guards the asymmetry where
        // extract_meeting_name_from_markdown scans every line for "# ".
        let input = "Some paragraph\n\n# H1 on line 3\n## Section\nbody";
        assert_eq!(strip_title_if_present(input), input);
    }

    #[test]
    fn test_strip_title_if_present_leading_whitespace_h1_stripped() {
        assert_eq!(
            strip_title_if_present("  # Title\n## Section\nbody"),
            "## Section\nbody"
        );
    }

    fn sample_cache_source() -> SummaryCacheSource {
        let template_fingerprint = stable_text_fingerprint("standard template prompt");
        build_summary_cache_source(
            "transcript body",
            "custom prompt",
            "standard_meeting",
            &template_fingerprint,
            3700,
            "ollama",
            "gemma3:1b",
            Some("http://localhost:11434"),
            None,
            None,
            None,
            None,
        )
    }

    fn test_template(section_title: &str) -> Template {
        Template {
            name: "Test".to_string(),
            description: "Test template".to_string(),
            sections: vec![crate::llm::templates::TemplateSection {
                title: section_title.to_string(),
                instruction: "Summarize this section".to_string(),
                format: "paragraph".to_string(),
                item_format: None,
                example_item_format: None,
            }],
        }
    }

    #[test]
    fn test_template_cache_fingerprint_changes_with_rendered_template() {
        assert_ne!(
            template_cache_fingerprint(&test_template("Summary")),
            template_cache_fingerprint(&test_template("Decisions"))
        );
    }

    #[test]
    fn test_legacy_english_markdown_field_is_cache_miss() {
        let raw = serde_json::json!({
            "markdown": "translated",
            "english_markdown": "# Old English\nBody"
        })
        .to_string();

        assert_eq!(
            extract_cached_english_markdown(&raw, &sample_cache_source(), Some("de")).unwrap(),
            None
        );
    }

    #[test]
    fn test_matching_source_changed_translation_target_reuses_cache() {
        let source = sample_cache_source();
        let raw = build_summary_result_json(
            "# Reunion\n## Points\nBonjour",
            "# Meeting\n## Points\nHello",
            source.clone(),
            Some("fr"),
            false,
            false,
        )
        .unwrap()
        .to_string();

        assert_eq!(
            extract_cached_english_markdown(&raw, &source, Some("de")).unwrap(),
            Some("# Meeting\n## Points\nHello".to_string())
        );
    }

    #[test]
    fn test_same_language_regeneration_rejects_cache() {
        let source = sample_cache_source();
        let raw = build_summary_result_json(
            "# Reunion\n## Points\nBonjour",
            "# Meeting\n## Points\nHello",
            source.clone(),
            Some("fr"),
            false,
            false,
        )
        .unwrap()
        .to_string();

        assert_eq!(
            extract_cached_english_markdown(&raw, &source, Some("fr")).unwrap(),
            None
        );
    }

    #[test]
    fn test_changed_summary_inputs_reject_cache() {
        let source = sample_cache_source();
        let template_fingerprint = source.template_fingerprint.clone();
        let raw = build_summary_result_json(
            "# Reunion\n## Points\nBonjour",
            "# Meeting\n## Points\nHello",
            source,
            Some("fr"),
            false,
            false,
        )
        .unwrap()
        .to_string();

        let changed_sources = [
            build_summary_cache_source(
                "changed transcript",
                "custom prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "ollama",
                "gemma3:1b",
                Some("http://localhost:11434"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "changed prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "ollama",
                "gemma3:1b",
                Some("http://localhost:11434"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "custom prompt",
                "daily_standup",
                &template_fingerprint,
                3700,
                "ollama",
                "gemma3:1b",
                Some("http://localhost:11434"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "custom prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "openai",
                "gemma3:1b",
                Some("http://localhost:11434"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "custom prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "ollama",
                "qwen2.5:3b",
                Some("http://localhost:11434"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "custom prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "ollama",
                "gemma3:1b",
                Some("http://localhost:11500"),
                None,
                None,
                None,
                None,
            ),
            build_summary_cache_source(
                "transcript body",
                "custom prompt",
                "standard_meeting",
                &template_fingerprint,
                3700,
                "ollama",
                "gemma3:1b",
                Some("http://localhost:11434"),
                Some("https://custom.example/v1"),
                Some(2048),
                Some(0.2),
                Some(0.9),
            ),
        ];

        for changed_source in changed_sources {
            assert_eq!(
                extract_cached_english_markdown(&raw, &changed_source, Some("de")).unwrap(),
                None
            );
        }
    }

    #[test]
    fn test_changed_template_content_rejects_cache() {
        let source = sample_cache_source();
        let raw = build_summary_result_json(
            "# Reunion\n## Points\nBonjour",
            "# Meeting\n## Points\nHello",
            source.clone(),
            Some("fr"),
            false,
            false,
        )
        .unwrap()
        .to_string();

        let changed_template = SummaryCacheSource {
            template_fingerprint: stable_text_fingerprint("changed template prompt"),
            ..source
        };

        assert_eq!(
            extract_cached_english_markdown(&raw, &changed_template, Some("de")).unwrap(),
            None
        );
    }

    #[test]
    fn test_changed_token_threshold_rejects_cache() {
        let source = sample_cache_source();
        let raw = build_summary_result_json(
            "# Reunion\n## Points\nBonjour",
            "# Meeting\n## Points\nHello",
            source.clone(),
            Some("fr"),
            false,
            false,
        )
        .unwrap()
        .to_string();

        let changed_threshold = SummaryCacheSource {
            token_threshold: 8192,
            ..source
        };

        assert_eq!(
            extract_cached_english_markdown(&raw, &changed_threshold, Some("de")).unwrap(),
            None
        );
    }

    #[test]
    fn test_result_json_strips_display_markdown_but_keeps_cache_title() {
        let result = build_summary_result_json(
            "# Translated Title\n## Decisions\nDone",
            "# English Title\n## Decisions\nDone",
            sample_cache_source(),
            Some("fr"),
            false,
            false,
        )
        .unwrap();

        assert_eq!(result["markdown"], "## Decisions\nDone");
        assert_eq!(
            result["english_cache"]["markdown"],
            "# English Title\n## Decisions\nDone"
        );
    }

    #[test]
    fn result_json_rejects_title_only_display_markdown() {
        assert_eq!(
            build_summary_result_json(
                "# Title",
                "# Title",
                sample_cache_source(),
                None,
                false,
                false,
            ),
            Err("Final summary contains no visible content after title removal".to_string())
        );
    }

    #[test]
    fn result_json_never_persists_reasoning_text() {
        let result = build_summary_result_json(
            "# Title\nVisible",
            "# Title\nVisible",
            sample_cache_source(),
            None,
            true,
            false,
        )
        .unwrap();
        assert_eq!(result["reasoning_stripped"], true);
        assert!(result.get("reasoning").is_none());
    }

    #[test]
    fn test_extract_cached_english_from_malformed_json_errors() {
        let raw = r#"{ not valid json"#;
        assert!(extract_cached_english_markdown(raw, &sample_cache_source(), Some("de")).is_err());
    }
}

#[cfg(test)]
pub(crate) mod pipeline_tests {
    /// The tests below share the process-wide summary cancellation registry (keyed by meeting id, and every
    /// test uses "m1"): run them one at a time or one's start cancels another's.
    static PIPELINE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    use super::*;
    use crate::test_support::test_pool;
    use serde_json::Value;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    pub(crate) struct RecordingHost {
        events: Mutex<Vec<(String, Value)>>,
    }

    impl RecordingHost {
        pub(crate) fn new() -> Arc<Self> {
            Arc::new(RecordingHost { events: Mutex::new(vec![]) })
        }

        fn names(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|(n, _)| n.clone()).collect()
        }
    }

    impl Host for RecordingHost {
        fn emit(&self, event: &str, payload: Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }

        fn app_data_dir(&self) -> std::path::PathBuf {
            std::env::temp_dir()
        }
    }

    fn env(host: Arc<RecordingHost>) -> OutcomeEnv {
        OutcomeEnv { host, builtin: None, hooks: Arc::new(NoHooks) }
    }

    async fn seed(pool: &SqlitePool) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'Standup', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Mette', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('a', 'm1', 'We ship on Friday.', 't', 3, 's1'),
             ('b', 'm1', 'I will write the notes.', 't', 75, NULL)",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO transcript_edits (meeting_id, line_id, text, speaker_id, created_at)
             VALUES ('m1', 'b', 'I will write the release notes.', NULL, ?)",
        )
        .bind(Utc::now().to_rfc3339())
        .execute(pool)
        .await
        .unwrap();
    }

    fn model_cfg(provider: &str) -> config::ModelConfig {
        config::ModelConfig { provider: provider.to_string(), model: "m".to_string(), ollama_endpoint: None }
    }

    #[tokio::test]
    async fn the_writeup_hint_is_built_for_a_model_on_this_device() {
        let pool = test_pool().await;
        seed(&pool).await;
        crate::database::repositories::dictionary::DictionaryRepository::create_term(&pool, "Hjørring").await.unwrap();
        let hint = writeup_spelling_hint(&pool, "m1", &model_cfg("builtin-ai")).await.expect("on-device gets the hint");
        assert!(hint.contains("Hjørring"), "{hint}");
    }

    #[tokio::test]
    async fn the_writeup_hint_puts_names_then_words_from_the_event_title_then_corrected_words() {
        use crate::database::repositories::dictionary::DictionaryRepository;
        let pool = test_pool().await;
        seed(&pool).await;
        sqlx::query("UPDATE meetings SET title = 'Budget with Hjørring', calendar_event_id = 'e1', calendar_source = 'google', calendar_attendees = ? WHERE id = 'm1'")
            .bind(r#"["Mette Fog"]"#)
            .execute(&pool)
            .await
            .unwrap();
        for word in ["Alpha", "Hjørring", "Budget"] {
            DictionaryRepository::create_term(&pool, word).await.unwrap();
        }
        DictionaryRepository::record_correction(&pool, "Ørsted", "ersted", "correction").await.unwrap();
        let hint = writeup_spelling_hint(&pool, "m1", &model_cfg("builtin-ai")).await.unwrap();
        let list = hint.rsplit(": ").next().unwrap().trim_end_matches('.');
        let names: Vec<&str> = list.split(", ").collect();
        assert_eq!(names[0], "Mette Fog");
        let mut from_event = vec![names[1], names[2]];
        from_event.sort();
        assert_eq!(from_event, ["Budget", "Hjørring"]);
        assert_eq!(&names[3..], &["Ørsted", "Alpha"]);

        // A meeting that did not come from an event has no event text: the title is not read as one.
        sqlx::query("UPDATE meetings SET calendar_event_id = NULL, calendar_attendees = NULL WHERE id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        let hint = writeup_spelling_hint(&pool, "m1", &model_cfg("builtin-ai")).await.unwrap();
        assert!(hint.contains("transcript: Ørsted, "), "{hint}");
        assert!(!hint.contains("Mette Fog"), "{hint}");
    }

    #[tokio::test]
    async fn the_writeup_hint_is_never_sent_to_a_cloud_summary_provider() {
        let pool = test_pool().await;
        seed(&pool).await;
        crate::database::repositories::dictionary::DictionaryRepository::create_term(&pool, "Hjørring").await.unwrap();
        for provider in ["claude", "openrouter", "openai", "groq", "custom-openai"] {
            assert_eq!(writeup_spelling_hint(&pool, "m1", &model_cfg(provider)).await, None, "{provider}");
        }
    }

    #[tokio::test]
    async fn kept_notes_outlive_the_attempt_and_go_when_the_outcome_is_written() {
        let pool = test_pool().await;
        seed(&pool).await;
        let host = RecordingHost::new();
        let started = Utc::now();
        SummaryProcessesRepository::create_or_reset_process(&pool, "m1", started).await.unwrap();

        let first = StoredProgress::load(env(host.clone()), pool.clone(), "m1".into(), started).await;
        assert_eq!(first.saved_notes("k"), None);
        first.save_notes("k", "## Topics\n- one").await;

        // The attempt dies; the next one for the same meeting finds the finished section.
        let restarted = started + ChronoDuration::nanoseconds(1);
        SummaryProcessesRepository::create_or_reset_process(&pool, "m1", restarted).await.unwrap();
        let second = StoredProgress::load(env(host.clone()), pool.clone(), "m1".into(), restarted).await;
        assert_eq!(second.saved_notes("k").as_deref(), Some("## Topics\n- one"));

        // A dead attempt cannot overwrite what the running one keeps.
        assert!(!SummaryProcessesRepository::save_progress(&pool, "m1", started, "{}").await.unwrap());

        // Notes from some other shape of text are ignored, not trusted.
        SummaryProcessesRepository::save_progress(&pool, "m1", restarted, r#"{"who":"nobody"}"#).await.unwrap();
        let other = StoredProgress::load(env(host.clone()), pool.clone(), "m1".into(), restarted).await;
        assert_eq!(other.saved_notes("k"), None);

        second.save_notes("k", "## Topics\n- one").await;
        SummaryProcessesRepository::update_process_completed(&pool, "m1", restarted, json!({ "markdown": "done" }), 1, 1.0)
            .await
            .unwrap();
        assert_eq!(SummaryProcessesRepository::load_progress(&pool, "m1").await.unwrap(), None);

        second.waiting(true);
        second.waiting(false);
        let events = host.events.lock().unwrap().clone();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].0, OUTCOME_WAITING);
        assert_eq!(events[0].1, json!({ "meetingId": "m1", "waiting": true }));
        assert_eq!(events[1].1, json!({ "meetingId": "m1", "waiting": false }));
    }

    #[tokio::test]
    async fn the_language_the_speech_engine_reported_is_read_from_the_meeting() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        seed(&pool).await;
        assert_eq!(transcribed_language(&pool, "m1").await, None);
        sqlx::query("UPDATE meetings SET transcription_language = 'da' WHERE id = 'm1'").execute(&pool).await.unwrap();
        assert_eq!(transcribed_language(&pool, "m1").await, Some("da".to_string()));
        assert_eq!(transcribed_language(&pool, "missing").await, None);
    }

    #[tokio::test]
    async fn the_model_input_has_timestamps_speakers_and_corrections() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        seed(&pool).await;
        assert_eq!(
            outcome_input_text(&pool, "m1").await.unwrap(),
            "[00:03] Mette: We ship on Friday.\n[01:15] I will write the release notes."
        );
    }

    #[tokio::test]
    async fn two_meetings_in_a_row_do_not_mix_in_the_model_input() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        seed(&pool).await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m2', 'Budget', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        // The same topic as m1 (a release date, the notes), said differently.
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, speaker_id) VALUES
             ('c', 'm2', 'We ship on Monday instead.', 't', 5, NULL),
             ('d', 'm2', 'Kasper writes the budget notes.', 't', 40, NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let first = outcome_input_text(&pool, "m1").await.unwrap();
        let second = outcome_input_text(&pool, "m2").await.unwrap();
        assert_eq!(second, "[00:05] We ship on Monday instead.\n[00:40] Kasper writes the budget notes.");
        for m1_only in ["Friday", "Mette", "release notes"] {
            assert!(!second.contains(m1_only), "m1's \"{m1_only}\" reached m2: {second}");
        }
        for m2_only in ["Monday", "Kasper", "budget"] {
            assert!(!first.contains(m2_only), "m2's \"{m2_only}\" reached m1: {first}");
        }
    }

    #[tokio::test]
    async fn writing_without_a_transcript_or_a_model_fails_plainly() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('empty', 'x', ?, ?)")
            .bind(Utc::now())
            .bind(Utc::now())
            .execute(&pool)
            .await
            .unwrap();
        let host = RecordingHost::new();
        let err = write_outcome(env(host.clone()), pool.clone(), "empty".into(), None).await.unwrap_err();
        assert_eq!(err, "There is no transcript to write an outcome from yet");

        seed(&pool).await;
        let err = write_outcome(env(host), pool, "m1".into(), None).await.unwrap_err();
        assert_eq!(err, "No summary model is set up. Open Settings to choose one.");
    }

    /// One local "OpenAI-compatible" server that answers every request with `reply`.
    pub(crate) async fn serve(reply: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else { return };
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0_u8; 4096];
                    loop {
                        let n = stream.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4) else { continue };
                        let len = std::str::from_utf8(&buf[..end])
                            .unwrap()
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().unwrap())
                            })
                            .unwrap_or(0);
                        if buf.len() >= end + len {
                            break;
                        }
                    }
                    let body = json!({ "choices": [{ "message": { "content": reply } }] }).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn writes_an_outcome_through_a_provider_and_says_so() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        seed(&pool).await;
        let endpoint = serve("# Friday ship\n\n## Summary\nThe release ships on Friday.\n").await;
        let custom = json!({ "endpoint": endpoint, "model": "m", "apiKey": null, "maxTokens": null, "temperature": null, "topP": null });
        sqlx::query(
            "INSERT INTO settings (id, provider, model, whisperModel, customOpenAIConfig) VALUES ('1', 'custom-openai', 'm', 'large-v3', ?)",
        )
        .bind(custom.to_string())
        .execute(&pool)
        .await
        .unwrap();

        let host = RecordingHost::new();
        let response = write_outcome(env(host.clone()), pool.clone(), "m1".into(), Some("en".into()))
            .await
            .unwrap();
        assert_eq!(response.message, "Summary generation started");

        for _ in 0..100 {
            if host.names().iter().any(|n| n == OUTCOME_WRITTEN || n == OUTCOME_FAILED) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(host.names(), vec![OUTCOME_WRITTEN.to_string()], "events: {:?}", host.events.lock().unwrap());
        assert_eq!(host.events.lock().unwrap()[0].1, json!({ "meetingId": "m1" }));

        let process = SummaryProcessesRepository::get_summary_data(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(process.status.to_lowercase(), "completed");
        assert!(process.result.unwrap().contains("The release ships on Friday."));
        // The model's title names the meeting.
        let title: String = sqlx::query_scalar("SELECT title FROM meetings WHERE id = 'm1'").fetch_one(&pool).await.unwrap();
        assert_eq!(title, "Friday ship");
    }

    #[tokio::test]
    async fn a_provider_error_becomes_outcome_failed_with_the_reason() {
        let _serial = PIPELINE_TEST_LOCK.lock().await;
        let pool = test_pool().await;
        seed(&pool).await;
        // Nothing listens on this port.
        let custom = json!({ "endpoint": "http://127.0.0.1:9", "model": "m", "apiKey": null, "maxTokens": null, "temperature": null, "topP": null });
        sqlx::query(
            "INSERT INTO settings (id, provider, model, whisperModel, customOpenAIConfig) VALUES ('1', 'custom-openai', 'm', 'large-v3', ?)",
        )
        .bind(custom.to_string())
        .execute(&pool)
        .await
        .unwrap();
        let host = RecordingHost::new();
        write_outcome(env(host.clone()), pool.clone(), "m1".into(), None).await.unwrap();
        for _ in 0..200 {
            if !host.names().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(host.names(), vec![OUTCOME_FAILED.to_string()]);
        let payload = host.events.lock().unwrap()[0].1.clone();
        assert_eq!(payload["meetingId"], "m1");
        assert!(payload["error"].as_str().unwrap().contains("Failed to send request to LLM"), "{payload}");
        let process = SummaryProcessesRepository::get_summary_data(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(process.status.to_lowercase(), "failed");
    }
}
