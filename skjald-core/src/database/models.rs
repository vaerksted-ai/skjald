use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct MeetingModel {
    pub id: String,
    pub title: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
    pub folder_path: Option<String>,
    /// Detected online-meeting platform (e.g. "zoom", "meet", "teams") this
    /// recording was started from, or `None` for a local in-room recording or
    /// one started manually without a detector click. Gates Phase 3's
    /// mic/system diarization split -- see `audio::diarization::run_diarization_inner`.
    pub platform: Option<String>,
    /// Real recording start/end (RFC3339), distinct from created_at/updated_at
    /// which are DB-write timestamps. `None` for meetings recorded before
    /// Phase 4 shipped. Used to time-match calendar events.
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// Terminal-state tracker for diarization: pending|running|completed|failed|
    /// unavailable. Reaching a terminal value (completed/failed/unavailable)
    /// is what triggers the `transcription.completed` webhook dispatch -- see
    /// `webhooks::dispatcher::dispatch_transcription_completed_webhook`.
    pub diarization_status: String,
    /// Canonical name of the meeting's one tag (see `tags`), if any.
    #[sqlx(default)]
    pub tag: Option<String>,
    /// How many people the person said were in the room, chosen at record start.
    /// `None` lets diarization work the number out, as it always did.
    #[sqlx(default)]
    pub expected_speaker_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::Type)]
#[sqlx(transparent)]
pub struct DateTimeUtc(pub DateTime<Utc>);

impl From<NaiveDateTime> for DateTimeUtc {
    fn from(naive: NaiveDateTime) -> Self {
        DateTimeUtc(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc))
    }
}

// Renamed from TranscriptSegment to Transcript to match the table name
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Transcript {
    pub id: String,
    pub meeting_id: String,
    pub transcript: String,
    pub timestamp: String,
    pub summary: Option<String>,
    pub action_items: Option<String>,
    pub key_points: Option<String>,
    // Recording-relative timestamps for audio-transcript synchronization
    pub audio_start_time: Option<f64>,
    pub audio_end_time: Option<f64>,
    pub duration: Option<f64>,
    pub speaker_id: Option<String>,
}

/// A diarized speaker identity. Global (not scoped by meeting) so a later
/// voice-enrollment feature can match a persisted `voiceprint` across meetings;
/// Phase 1 diarization only ever creates fresh rows for the meeting it ran on.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Speaker {
    pub id: String,
    pub display_name: String,
    pub voiceprint: Option<Vec<u8>>,
    pub embedding_model: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct SummaryProcess {
    pub meeting_id: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub error: Option<String>,
    pub result: Option<String>, // JSON
    pub start_time: Option<chrono::DateTime<chrono::Utc>>,
    pub end_time: Option<chrono::DateTime<chrono::Utc>>,
    pub chunk_count: i64,
    pub processing_time: f64,
    pub metadata: Option<String>, // JSON
    pub result_backup: Option<String>, // Backup of result before regeneration
    pub result_backup_timestamp: Option<chrono::DateTime<chrono::Utc>>, // When backup was created
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct TranscriptChunk {
    pub meeting_id: String,
    pub meeting_name: Option<String>,
    pub transcript_text: String,
    pub model: String,
    pub model_name: String,
    pub chunk_size: Option<i64>,
    pub overlap: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Setting {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[sqlx(rename = "whisperModel")]
    #[serde(rename = "whisperModel")]
    pub whisper_model: String,
    #[sqlx(rename = "groqApiKey")]
    #[serde(rename = "groqApiKey")]
    pub groq_api_key: Option<String>,
    #[sqlx(rename = "openaiApiKey")]
    #[serde(rename = "openaiApiKey")]
    pub openai_api_key: Option<String>,
    #[sqlx(rename = "anthropicApiKey")]
    #[serde(rename = "anthropicApiKey")]
    pub anthropic_api_key: Option<String>,
    #[sqlx(rename = "ollamaApiKey")]
    #[serde(rename = "ollamaApiKey")]
    pub ollama_api_key: Option<String>,
    #[sqlx(rename = "openRouterApiKey")]
    #[serde(rename = "openRouterApiKey")]
    pub open_router_api_key: Option<String>,
    #[sqlx(rename = "ollamaEndpoint")]
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
    /// Custom OpenAI-compatible endpoint configuration stored as JSON
    #[sqlx(rename = "customOpenAIConfig")]
    #[serde(rename = "customOpenAIConfig")]
    pub custom_openai_config: Option<String>,
}

impl Setting {
    /// Parse the custom OpenAI config from JSON string
    pub fn get_custom_openai_config(&self) -> Option<crate::custom_openai::CustomOpenAIConfig> {
        self.custom_openai_config.as_ref().and_then(|json| {
            serde_json::from_str(json).ok()
        })
    }
}

#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct TranscriptSetting {
    pub id: String,
    pub provider: String,
    pub model: String,
    #[sqlx(rename = "whisperApiKey")]
    #[serde(rename = "whisperApiKey")]
    pub whisper_api_key: Option<String>,
    #[sqlx(rename = "deepgramApiKey")]
    #[serde(rename = "deepgramApiKey")]
    pub deepgram_api_key: Option<String>,
    #[sqlx(rename = "elevenLabsApiKey")]
    #[serde(rename = "elevenLabsApiKey")]
    pub eleven_labs_api_key: Option<String>,
    #[sqlx(rename = "groqApiKey")]
    #[serde(rename = "groqApiKey")]
    pub groq_api_key: Option<String>,
    #[sqlx(rename = "openaiApiKey")]
    #[serde(rename = "openaiApiKey")]
    pub openai_api_key: Option<String>,
}

/// A single learned vocabulary term in the shared dictionary (see
/// `database/repositories/dictionary.rs`), surfaced to the frontend for the
/// dictionary management page (list/rename/delete).
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct DictionaryEntry {
    pub id: String,
    pub term: String,
    pub source: String,
    pub frequency: i64,
    pub first_seen: chrono::DateTime<chrono::Utc>,
    pub last_seen: chrono::DateTime<chrono::Utc>,
    pub misheard: Option<String>,
}

/// A single persisted dictation (push-to-talk transcription pasted at the cursor),
/// shown alongside meetings on the unified transcripts page.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct DictationEntry {
    pub id: String,
    pub text: String,
    pub created_at: String,
    pub duration_ms: Option<i64>,
}

/// A registered outbound webhook endpoint. `event_types` is a JSON array of
/// event-type strings (e.g. `["transcription.completed"]`); the dispatcher
/// fetches all enabled rows and filters in Rust rather than joining a
/// separate event-type table.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Webhook {
    pub id: String,
    pub url: String,
    /// Never sent to the frontend after creation except via explicit reveal/regenerate flows.
    pub secret: String,
    pub description: Option<String>,
    pub event_types: String,
    pub enabled: bool,
    pub payload_mode: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    /// User-facing destination name ("Maskin", "CRM webhook").
    pub name: Option<String>,
    /// Include the consent record in outcome payloads. The transcript flag
    /// is `payload_mode == "full_content"` -- see [`Webhook::send_transcript`].
    pub send_consent: bool,
    /// The one tag this destination sends outcomes for on its own.
    pub auto_tag: Option<String>,
}

impl Webhook {
    pub fn send_transcript(&self) -> bool {
        self.payload_mode == "full_content"
    }
}

/// A single delivery attempt log entry for a webhook event, including retry
/// bookkeeping (`attempt_count`/`next_retry_at`) so a crashed app can resume
/// pending deliveries on next startup.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct WebhookDelivery {
    pub id: String,
    pub webhook_id: String,
    pub event_type: String,
    pub payload: String,
    pub payload_mode: String,
    pub status: String,
    pub attempt_count: i64,
    pub max_attempts: i64,
    pub next_retry_at: Option<chrono::DateTime<chrono::Utc>>,
    pub last_error: Option<String>,
    pub response_status_code: Option<i64>,
    pub response_body_snippet: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
    pub delivered_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Set for outcome deliveries; NULL for transcription.completed and test pings.
    pub meeting_id: Option<String>,
    /// Hex SHA-256 of `payload`.
    pub payload_hash: Option<String>,
}

/// A free-text tag. `name` is unique case-insensitively (COLLATE NOCASE).
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// One correction overlaid on a transcript line. `text` / `speaker_id` are
/// `None` when that part of the line is unchanged.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct TranscriptEdit {
    pub meeting_id: String,
    pub line_id: String,
    pub text: Option<String>,
    pub speaker_id: Option<String>,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

/// Single-row settings for the inbound local REST API (loopback-only, API-key
/// gated). Kept separate from the general `settings` table since this is a
/// distinct, security-sensitive concern checked on every inbound request.
/// `hashed_api_key` is a SHA-256 hash — the plaintext key is shown to the user
/// exactly once at generation time and never persisted or returned again.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct LocalApiSettings {
    pub id: String,
    pub enabled: bool,
    pub port: i64,
    pub hashed_api_key: Option<String>,
    pub key_created_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// Single-row OAuth token storage for the connected Google account (Phase 4:
/// calendar attendee suggestions). Plaintext, mirroring `LocalApiSettings` --
/// unlike the local API key, these tokens must be read back to call the
/// Calendar API and to refresh, so hashing isn't an option.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct GoogleCalendarConnection {
    pub id: String,
    pub google_account_email: String,
    pub access_token: String,
    pub refresh_token: String,
    pub token_expires_at: chrono::DateTime<chrono::Utc>,
    pub scope: String,
    pub connected_at: chrono::DateTime<chrono::Utc>,
}

/// Single-row OAuth token storage for the connected Microsoft account
/// (Microsoft Outlook/365 Calendar fast-follow to Phase 4). Mirrors
/// `GoogleCalendarConnection` exactly, in its own table so both providers can
/// be connected simultaneously.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct MicrosoftCalendarConnection {
    pub id: String,
    pub microsoft_account_email: String,
    pub access_token: String,
    pub refresh_token: String,
    pub token_expires_at: chrono::DateTime<chrono::Utc>,
    pub scope: String,
    pub connected_at: chrono::DateTime<chrono::Utc>,
}

/// A saved quote. See `migrations/20261003000000_add_quotes.sql`.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct Quote {
    pub id: String,
    pub meeting_id: String,
    pub line_id: Option<String>,
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub speaker_name: Option<String>,
    pub text: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}
