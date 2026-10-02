use log::{debug as log_debug, error as log_error, info as log_info, warn as log_warn};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;
use uuid::Uuid;

use crate::{
    audio::voiceprint,
    database::{
        models::MeetingModel,
        repositories::{
            meeting::MeetingsRepository, setting::SettingsRepository,
            speaker::{SpeakersRepository, ME_SPEAKER_ID}, transcript::TranscriptsRepository,
        },
    },
    state::AppState,
    summary::CustomOpenAIConfig,
};

// Hardcoded server URL
const APP_SERVER_URL: &str = "http://localhost:5167";

#[derive(Debug, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub success: bool,
    pub data: Option<T>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    /// RFC3339 timestamp, used by the unified transcripts page to sort meetings and
    /// dictations into one chronological list.
    #[serde(rename = "createdAt")]
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptSearchResult {
    pub id: String,
    pub title: String,
    #[serde(rename = "matchContext")]
    pub match_context: String,
    pub timestamp: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProfileRequest {
    pub email: String,
    pub license_key: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveProfileRequest {
    pub id: String,
    pub email: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateProfileRequest {
    pub email: String,
    pub license_key: String,
    pub company: String,
    pub position: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ModelConfig {
    pub provider: String,
    pub model: String,
    #[serde(rename = "whisperModel")]
    pub whisper_model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveModelConfigRequest {
    pub provider: String,
    pub model: String,
    #[serde(rename = "whisperModel")]
    pub whisper_model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
    #[serde(rename = "ollamaEndpoint")]
    pub ollama_endpoint: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GetApiKeyRequest {
    pub provider: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptConfig {
    pub provider: String,
    pub model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveTranscriptConfigRequest {
    pub provider: String,
    pub model: String,
    #[serde(rename = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RecommendedTranscriptEngine {
    pub provider: String,
    pub model: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DeleteMeetingRequest {
    pub meeting_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingDetails {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub transcripts: Vec<MeetingTranscript>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingTranscript {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    // Recording-relative timestamps for audio-transcript synchronization
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_start_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_end_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker_name: Option<String>,
}

/// Meeting metadata without transcripts (for pagination)
#[derive(Debug, Serialize, Deserialize)]
pub struct MeetingMetadata {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder_path: Option<String>,
}

/// Paginated transcripts response with total count
#[derive(Debug, Serialize, Deserialize)]
pub struct PaginatedTranscriptsResponse {
    pub transcripts: Vec<MeetingTranscript>,
    pub total_count: i64,
    pub has_more: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveMeetingTitleRequest {
    pub meeting_id: String,
    pub title: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveMeetingSummaryRequest {
    pub meeting_id: String,
    pub summary: serde_json::Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SaveTranscriptRequest {
    pub meeting_title: String,
    pub transcripts: Vec<TranscriptSegment>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub id: String,
    pub text: String,
    pub timestamp: String,
    // NEW: Recording-relative timestamps for playback synchronization
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_start_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_end_time: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration: Option<f64>,
    /// 0..1, from the engine's own word probabilities; None when it gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    /// The word the engine was least sure of, and where it stands in `text`
    /// (Unicode scalar offsets, end exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_word: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain_end: Option<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: Option<String>,
    pub email: String,
    pub license_key: String,
    pub company: Option<String>,
    pub position: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub is_licensed: bool,
}

// Helper function to get auth token from store (optional)
#[allow(dead_code)]
async fn get_auth_token<R: Runtime>(app: &AppHandle<R>) -> Option<String> {
    let store = match app.store("store.json") {
        Ok(store) => store,
        Err(_) => return None,
    };

    match store.get("authToken") {
        Some(token) => {
            if let Some(token_str) = token.as_str() {
                let truncated = token_str.chars().take(20).collect::<String>();
                log_info!("Found auth token: {}", truncated);
                Some(token_str.to_string())
            } else {
                log_warn!("Auth token is not a string");
                None
            }
        }
        None => {
            log_warn!("No auth token found in store");
            None
        }
    }
}

// Helper function to get server address - now hardcoded
async fn get_server_address<R: Runtime>(_app: &AppHandle<R>) -> Result<String, String> {
    log_info!("Using hardcoded server URL: {}", APP_SERVER_URL);
    Ok(APP_SERVER_URL.to_string())
}

// Generic API call function with optional authentication
async fn make_api_request<R: Runtime, T: for<'de> Deserialize<'de>>(
    app: &AppHandle<R>,
    endpoint: &str,
    method: &str,
    body: Option<&str>,
    additional_headers: Option<HashMap<String, String>>,
    auth_token: Option<String>, // Pass auth token from frontend
) -> Result<T, String> {
    let client = reqwest::Client::new();
    let server_url = get_server_address(app).await?;

    let url = format!("{}{}", server_url, endpoint);
    log_info!("Making {} request to: {}", method, url);

    let mut request = match method.to_uppercase().as_str() {
        "GET" => client.get(&url),
        "POST" => client.post(&url),
        "PUT" => client.put(&url),
        "DELETE" => client.delete(&url),
        _ => return Err(format!("Unsupported HTTP method: {}", method)),
    };

    // Add authorization header if auth token is provided
    if let Some(token) = auth_token {
        log_info!("Adding authorization header");
        request = request.header("Authorization", format!("Bearer {}", token));
    } else {
        log_warn!("No auth token provided, making unauthenticated request");
    }

    request = request.header("Content-Type", "application/json");

    // Add additional headers if provided
    if let Some(headers) = additional_headers {
        for (key, value) in headers {
            request = request.header(&key, &value);
        }
    }

    // Add body if provided
    if let Some(body_str) = body {
        request = request.body(body_str.to_string());
    }

    let response = request.send().await.map_err(|e| {
        let error_msg = format!("Request failed: {}", e);
        log_error!("{}", error_msg);
        error_msg
    })?;

    let status = response.status();
    log_info!("Response status: {}", status);

    if !status.is_success() {
        let error_text = response
            .text()
            .await
            .unwrap_or_else(|_| "Unknown error".to_string());
        let error_msg = format!("HTTP {}: {}", status, error_text);
        log_error!("{}", error_msg);
        return Err(error_msg);
    }

    let response_text = response.text().await.map_err(|e| {
        let error_msg = format!("Failed to read response: {}", e);
        log_error!("{}", error_msg);
        error_msg
    })?;

    // Safely truncate response for logging, respecting UTF-8 character boundaries
    let truncated = response_text.chars().take(200).collect::<String>();
    log_info!("Response body: {}", truncated);

    serde_json::from_str(&response_text).map_err(|e| {
        let error_msg = format!("Failed to parse JSON: {}", e);
        log_error!("{}", error_msg);
        error_msg
    })
}

// API Commands for Tauri

#[tauri::command]
pub async fn api_get_meetings<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    auth_token: Option<String>,
) -> Result<Vec<Meeting>, String> {
    log_info!(
        "api_get_meetings called with auth_token(native) : {}",
        auth_token.is_some()
    );
    let pool = state.db_manager.pool();
    let meetings: Result<Vec<MeetingModel>, sqlx::Error> =
        MeetingsRepository::get_meetings(pool).await;

    match meetings {
        Ok(meeting_models) => {
            log_info!("Successfully got {} meetings", meeting_models.len());

            let result: Vec<Meeting> = meeting_models
                .into_iter()
                .map(|m| Meeting {
                    id: m.id,
                    title: m.title,
                    created_at: m.created_at.0.to_rfc3339(),
                })
                .collect();
            Ok(result)
        }
        Err(e) => {
            log_error!("Error getting meetings: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_search_transcripts<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    query: String,
    auth_token: Option<String>,
) -> Result<Vec<TranscriptSearchResult>, String> {
    log_info!(
        "api_search_transcripts called with query: '{}', auth_token: {}",
        query,
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();

    match TranscriptsRepository::search_transcripts(pool, &query).await {
        Ok(results) => {
            log_info!(
                "Search completed successfully with {} results.",
                results.len()
            );
            Ok(results)
        }
        Err(e) => {
            log_error!("Error searching transcripts for query '{}': {}", query, e);
            Err(format!("Failed to search transcripts: {}", e))
        }
    }
}

#[tauri::command]
pub async fn api_get_profile<R: Runtime>(
    app: AppHandle<R>,
    email: String,
    license_key: String,
    auth_token: Option<String>,
) -> Result<Profile, String> {
    log_info!(
        "api_get_profile called for email: {}, auth_token: {}",
        email,
        auth_token.is_some()
    );

    let profile_request = ProfileRequest { email, license_key };
    let body = serde_json::to_string(&profile_request).map_err(|e| e.to_string())?;

    make_api_request::<R, Profile>(&app, "/get-profile", "POST", Some(&body), None, auth_token)
        .await
}

#[tauri::command]
pub async fn api_save_profile<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    email: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_profile called for email: {}, auth_token: {}",
        email,
        auth_token.is_some()
    );

    let save_request = SaveProfileRequest { id, email };
    let body = serde_json::to_string(&save_request).map_err(|e| e.to_string())?;

    make_api_request::<R, serde_json::Value>(
        &app,
        "/save-profile",
        "POST",
        Some(&body),
        None,
        auth_token,
    )
    .await
}

#[tauri::command]
pub async fn api_update_profile<R: Runtime>(
    app: AppHandle<R>,
    email: String,
    license_key: String,
    company: String,
    position: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_update_profile called for email: {}, auth_token: {}",
        email,
        auth_token.is_some()
    );

    let update_request = UpdateProfileRequest {
        email,
        license_key,
        company,
        position,
    };
    let body = serde_json::to_string(&update_request).map_err(|e| e.to_string())?;

    make_api_request::<R, serde_json::Value>(
        &app,
        "/update-profile",
        "POST",
        Some(&body),
        None,
        auth_token,
    )
    .await
}

#[tauri::command]
pub async fn api_get_model_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    _auth_token: Option<String>,
) -> Result<Option<ModelConfig>, String> {
    log_info!("api_get_model_config called (native)");
    let pool = state.db_manager.pool();

    match SettingsRepository::get_model_config(pool).await {
        Ok(Some(config)) => {
            log_info!(
                "✅ Found model config in database: provider={}, model={}, whisperModel={}, ollamaEndpoint={:?}",
                &config.provider,
                &config.model,
                &config.whisper_model,
                &config.ollama_endpoint
            );
            match SettingsRepository::get_api_key(pool, &config.provider).await {
                Ok(api_key) => {
                    log_info!("Successfully retrieved model config and API key.");
                    Ok(Some(ModelConfig {
                        provider: config.provider,
                        model: config.model,
                        whisper_model: config.whisper_model,
                        api_key,
                        ollama_endpoint: config.ollama_endpoint,
                    }))
                }
                Err(e) => {
                    log_error!(
                        "Failed to get API key for provider {}: {}",
                        &config.provider,
                        e
                    );
                    Err(e.to_string())
                }
            }
        }
        Ok(None) => {
            log_warn!("⚠️ No model config found in database - database may be empty or settings table not initialized");
            Ok(None)
        }
        Err(e) => {
            log_error!("❌ Failed to get model config from database: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_save_model_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    model: String,
    whisper_model: String,
    api_key: Option<String>,
    ollama_endpoint: Option<String>,
    _auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "💾 api_save_model_config called (native): provider='{}', model='{}', whisperModel='{}', ollamaEndpoint={:?}",
        &provider,
        &model,
        &whisper_model,
        &ollama_endpoint
    );
    let pool = state.db_manager.pool();

    if let Err(e) = SettingsRepository::save_model_config(
        pool,
        &provider,
        &model,
        &whisper_model,
        ollama_endpoint.as_deref(),
    )
    .await
    {
        log_error!("❌ Failed to save model config to database: {}", e);
        return Err(e.to_string());
    }

    // Skip API key saving for custom-openai provider (it uses customOpenAIConfig JSON instead)
    if let Some(key) = api_key {
        if !key.is_empty() && provider != "custom-openai" {
            log_info!("🔑 API key provided, saving...");
            if let Err(e) = SettingsRepository::save_api_key(pool, &provider, &key).await {
                log_error!("❌ Failed to save API key: {}", e);
                return Err(e.to_string());
            }
        }
    }

    // Trigger graceful shutdown of built-in AI sidecar if it's running
    // This ensures that if the user switched models/providers, the old one is cleaned up
    // The shutdown happens in the background, so it won't block the UI
    if let Err(e) = crate::summary::summary_engine::client::shutdown_sidecar_gracefully().await {
        log_warn!("Failed to initiate graceful sidecar shutdown: {}", e);
    }

    log_info!("✅ Successfully saved model configuration to database");
    Ok(
        serde_json::json!({ "status": "success", "message": "Model configuration saved successfully" }),
    )
}

#[tauri::command]
pub async fn api_get_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<String, String> {
    log_info!(
        "api_get_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::get_api_key(&state.db_manager.pool(), &provider).await {
        Ok(key) => {
            log_info!(
                "Successfully retrieved API key for provider '{}'.",
                &provider
            );
            Ok(key.unwrap_or_default())
        }
        Err(e) => {
            log_error!("Failed to get API key for provider '{}': {}", &provider, e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_get_recommended_transcript_engine() -> Result<RecommendedTranscriptEngine, String> {
    let (provider, model) = crate::config::recommend_transcript_engine_for_current_system();
    Ok(RecommendedTranscriptEngine {
        provider: provider.to_string(),
        model: model.to_string(),
    })
}

#[tauri::command]
pub async fn api_get_transcript_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    _auth_token: Option<String>,
) -> Result<Option<TranscriptConfig>, String> {
    log_info!("api_get_transcript_config called (native)");
    let pool = state.db_manager.pool();

    match SettingsRepository::get_transcript_config(pool).await {
        Ok(Some(config)) => {
            log_info!(
                "Found transcript config: provider={}, model={}",
                &config.provider,
                &config.model
            );
            match SettingsRepository::get_transcript_api_key(pool, &config.provider).await {
                Ok(api_key) => {
                    log_info!("Successfully retrieved transcript config and API key.");
                    Ok(Some(TranscriptConfig {
                        provider: config.provider,
                        model: config.model,
                        api_key,
                    }))
                }
                Err(e) => {
                    log_error!(
                        "Failed to get transcript API key for provider {}: {}",
                        &config.provider,
                        e
                    );
                    Err(e.to_string())
                }
            }
        }
        Ok(None) => {
            log_info!("No transcript config found, returning default.");
            Ok(Some(TranscriptConfig {
                provider: "parakeet".to_string(),
                model: crate::config::DEFAULT_PARAKEET_MODEL.to_string(),
                api_key: None,
            }))
        }
        Err(e) => {
            log_error!("Failed to get transcript config: {}", e);
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_save_transcript_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    model: String,
    api_key: Option<String>,
    _auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_transcript_config called (native) for provider '{}'",
        &provider
    );
    let pool = state.db_manager.pool();

    if let Err(e) = SettingsRepository::save_transcript_config(pool, &provider, &model).await {
        log_error!("Failed to save transcript config: {}", e);
        return Err(e.to_string());
    }

    if let Some(key) = api_key {
        if !key.is_empty() {
            log_info!("API key provided, saving for transcript provider...");
            if let Err(e) = SettingsRepository::save_transcript_api_key(pool, &provider, &key).await
            {
                log_error!("Failed to save transcript API key: {}", e);
                return Err(e.to_string());
            }
        }
    }

    log_info!("Successfully saved transcript configuration.");
    Ok(
        serde_json::json!({ "status": "success", "message": "Transcript configuration saved successfully" }),
    )
}

#[tauri::command]
pub async fn api_get_transcript_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<String, String> {
    log_info!(
        "api_get_transcript_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::get_transcript_api_key(&state.db_manager.pool(), &provider).await {
        Ok(key) => {
            log_info!(
                "Successfully retrieved transcript API key for provider '{}'.",
                &provider
            );
            Ok(key.unwrap_or_default())
        }
        Err(e) => {
            log_error!(
                "Failed to get transcript API key for provider '{}': {}",
                &provider,
                e
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_delete_api_key<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    provider: String,
    _auth_token: Option<String>,
) -> Result<(), String> {
    log_info!(
        "log_api_delete_api_key called (native) for provider '{}'",
        &provider
    );
    match SettingsRepository::delete_api_key(&state.db_manager.pool(), &provider).await {
        Ok(_) => {
            log_info!("Successfully deleted API key for provider '{}'.", &provider);
            Ok(())
        }
        Err(e) => {
            log_error!(
                "Failed to delete API key for provider '{}': {}",
                &provider,
                e
            );
            Err(e.to_string())
        }
    }
}

#[tauri::command]
pub async fn api_delete_meeting<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_delete_meeting called for meeting_id(native): {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();

    // Delete promises "Recording, transcript, outcome and notes are removed from
    // this phone", so the meeting's own folder (audio, transcript files) goes too.
    let folder_path = MeetingsRepository::get_meeting_metadata(pool, &meeting_id)
        .await
        .ok()
        .flatten()
        .and_then(|m| m.folder_path);

    match MeetingsRepository::delete_meeting(pool, &meeting_id).await {
        Ok(true) => {
            log_info!("Successfully deleted meeting {}", meeting_id);
            if let Some(folder) = folder_path {
                remove_meeting_folder(&_app, std::path::Path::new(&folder)).await;
            }
            Ok(serde_json::json!({
                "status": "success",
                "message": "Meeting deleted successfully"
            }))
        }
        Ok(false) => {
            log_warn!("Meeting not found or already deleted: {}", meeting_id);
            Err(format!(
                "Meeting not found or could not be deleted: {}",
                meeting_id
            ))
        }
        Err(e) => {
            log_error!("Error deleting meeting {}: {}", meeting_id, e);
            Err(format!("Failed to delete meeting: {}", e))
        }
    }
}

/// Removes a deleted meeting's folder, but only one that lives inside a
/// recordings folder Skjald manages (the configured one or the default) --
/// never an arbitrary path that happens to be stored on the row.
async fn remove_meeting_folder<R: Runtime>(app: &AppHandle<R>, folder: &std::path::Path) {
    if !folder.exists() {
        return; // already gone
    }
    let roots = crate::retention::recordings_roots(app).await;
    if !crate::retention::inside_roots(folder, &roots) {
        log_warn!("Not removing meeting folder outside the recordings folder: {:?}", folder);
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(folder) {
        log_error!("Failed to remove meeting folder {:?}: {}", folder, e);
    }
}

/// "Discard these 7 seconds": removes the folder a just-stopped, unsaved
/// recording was written to. Refuses a folder any saved meeting still points
/// at, and (like delete) anything outside the recordings folder.
#[tauri::command]
pub async fn api_discard_recording_folder<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    folder_path: String,
) -> Result<(), String> {
    let pool = state.db_manager.pool();
    let referenced: Option<(i64,)> = sqlx::query_as("SELECT 1 FROM meetings WHERE folder_path = ? LIMIT 1")
        .bind(&folder_path)
        .fetch_optional(pool)
        .await
        .map_err(|e| format!("Failed to check the recording folder: {}", e))?;
    if referenced.is_some() {
        return Err("That recording belongs to a saved session".to_string());
    }
    remove_meeting_folder(&app, std::path::Path::new(&folder_path)).await;
    Ok(())
}

#[tauri::command]
pub async fn api_get_meeting<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    state: tauri::State<'_, AppState>,
    auth_token: Option<String>,
) -> Result<MeetingDetails, String> {
    log_info!(
        "api_get_meeting called(native) for meeting_id: {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting(pool, &meeting_id).await {
        Ok(Some(meeting)) => {
            log_info!("Successfully retrieved meeting {}", meeting_id);
            Ok(meeting)
        }
        Ok(None) => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err(format!("Meeting not found: {}", meeting_id))
        }
        Err(e) => {
            log_error!("Error retrieving meeting {}: {}", meeting_id, e);
            Err(format!("Failed to retrieve meeting: {}", e))
        }
    }
}

/// Get meeting metadata without transcripts (for pagination)
#[tauri::command]
pub async fn api_get_meeting_metadata<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    state: tauri::State<'_, AppState>,
) -> Result<MeetingMetadata, String> {
    log_info!("api_get_meeting_metadata called for meeting_id: {}", meeting_id);

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting_metadata(pool, &meeting_id).await {
        Ok(Some(meeting)) => {
            log_info!("Successfully retrieved meeting metadata {}", meeting_id);
            Ok(MeetingMetadata {
                id: meeting.id,
                title: meeting.title,
                created_at: meeting.created_at.0.to_rfc3339(),
                updated_at: meeting.updated_at.0.to_rfc3339(),
                folder_path: meeting.folder_path,
            })
        }
        Ok(None) => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err(format!("Meeting not found: {}", meeting_id))
        }
        Err(e) => {
            log_error!("Error retrieving meeting metadata {}: {}", meeting_id, e);
            Err(format!("Failed to retrieve meeting metadata: {}", e))
        }
    }
}

/// Get paginated transcripts for a meeting
#[tauri::command]
pub async fn api_get_meeting_transcripts<R: Runtime>(
    _app: AppHandle<R>,
    meeting_id: String,
    limit: i64,
    offset: i64,
    state: tauri::State<'_, AppState>,
) -> Result<PaginatedTranscriptsResponse, String> {
    log_info!(
        "api_get_meeting_transcripts called for meeting_id: {}, limit: {}, offset: {}",
        meeting_id,
        limit,
        offset
    );

    let pool = state.db_manager.pool();

    match MeetingsRepository::get_meeting_transcripts_paginated(pool, &meeting_id, limit, offset).await {
        Ok((transcripts, total_count)) => {
            log_info!(
                "Successfully retrieved {} transcripts for meeting {} (total: {})",
                transcripts.len(),
                meeting_id,
                total_count
            );

            // Look up speaker display names for any diarized rows before converting.
            let speaker_ids: Vec<String> = transcripts
                .iter()
                .filter_map(|t| t.speaker_id.clone())
                .collect::<std::collections::HashSet<_>>()
                .into_iter()
                .collect();
            let speaker_names: std::collections::HashMap<String, String> =
                match SpeakersRepository::get_speakers_by_ids(pool, &speaker_ids).await {
                    Ok(speakers) => speakers
                        .into_iter()
                        .map(|s| (s.id, s.display_name))
                        .collect(),
                    Err(e) => {
                        log_error!("Failed to fetch speakers for meeting {}: {}", meeting_id, e);
                        std::collections::HashMap::new()
                    }
                };

            // Convert Transcript to MeetingTranscript
            let meeting_transcripts = transcripts
                .into_iter()
                .map(|t| {
                    let speaker_name = t
                        .speaker_id
                        .as_ref()
                        .and_then(|id| speaker_names.get(id).cloned());
                    MeetingTranscript {
                        id: t.id,
                        text: t.transcript,
                        timestamp: t.timestamp,
                        audio_start_time: t.audio_start_time,
                        audio_end_time: t.audio_end_time,
                        duration: t.duration,
                        speaker_id: t.speaker_id,
                        speaker_name,
                    }
                })
                .collect::<Vec<_>>();

            let has_more = (offset + meeting_transcripts.len() as i64) < total_count;

            Ok(PaginatedTranscriptsResponse {
                transcripts: meeting_transcripts,
                total_count,
                has_more,
            })
        }
        Err(e) => {
            log_error!("Error retrieving transcripts for meeting {}: {}", meeting_id, e);
            Err(format!("Failed to retrieve transcripts: {}", e))
        }
    }
}

#[tauri::command]
pub async fn api_save_meeting_title<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
    title: String,
    auth_token: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_meeting_title called for meeting_id: {}, auth_token: {}",
        meeting_id,
        auth_token.is_some()
    );
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err("A meeting needs a title".to_string());
    }
    let pool = state.db_manager.pool();
    match MeetingsRepository::update_meeting_title(pool, &meeting_id, &title).await {
        Ok(true) => {
            log_info!("Successfully saved meeting title");
            crate::meeting_markdown::sync_metadata_title(pool, &meeting_id, &title).await;
            crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;
            Ok(serde_json::json!({"message": "Meeting title saved successfully"}))
        }
        Ok(false) => {
            log_error!("No meeting found with id {}", meeting_id);
            Err(format!("No meeting found with id {}", meeting_id))
        }
        Err(e) => {
            log_error!("Failed to update meeting {}", e);
            Err(format!("Failed to update meeting: {}", e))
        }
    }
}

/// Resolves diarization's two purely-synchronous outcomes for a just-saved
/// meeting -- models not downloaded yet (`unavailable`), or `start_diarization`
/// failing to even spawn because another meeting's diarization already holds
/// the single-flight guard (`failed`) -- and dispatches the
/// `transcription.completed` webhook for either one itself, since nothing
/// else will. Everything else (the real `pending` -> `running` ->
/// `completed`/`failed` progression) resolves later, asynchronously, from
/// `run_diarization`'s own terminal-state transitions -- see
/// `webhooks::dispatcher::dispatch_transcription_completed_webhook`. Returns
/// the resolved status so the caller's response can preserve the frontend's
/// existing `unavailable` fallback check.
async fn start_diarization_or_dispatch_sync_outcome<R: Runtime>(
    app: &AppHandle<R>,
    pool: &sqlx::SqlitePool,
    meeting_id: &str,
) -> String {
    if !crate::audio::diarization::is_diarization_models_ready() {
        crate::recording_session::end_background_work(app);
        return dispatch_sync_diarization_outcome(pool, meeting_id, "unavailable").await;
    }

    let start_result =
        crate::audio::diarization::start_diarization(app.clone(), meeting_id.to_string()).await;
    if start_result.is_err() {
        crate::recording_session::end_background_work(app);
    }
    resolve_diarization_start_result(pool, meeting_id, start_result).await
}

/// Persists `status` as the meeting's `diarization_status` and dispatches the
/// `transcription.completed` webhook for it, returning `status` back for the
/// caller's convenience. Split out from `start_diarization_or_dispatch_sync_outcome`
/// so this DB/webhook logic is unit-testable without a real `AppHandle`.
async fn dispatch_sync_diarization_outcome(
    pool: &sqlx::SqlitePool,
    meeting_id: &str,
    status: &str,
) -> String {
    if let Err(e) = MeetingsRepository::set_diarization_status(pool, meeting_id, status).await {
        log_error!(
            "Failed to set diarization_status = {} for meeting {}: {}",
            status,
            meeting_id,
            e
        );
    }
    crate::webhooks::dispatcher::dispatch_transcription_completed_webhook(pool, meeting_id, status)
        .await;
    status.to_string()
}

/// Resolves the outcome of a `start_diarization` attempt: `Err` (a
/// single-flight collision with another meeting's diarization) resolves and
/// dispatches synchronously as `failed`; `Ok` defers to the background job,
/// which dispatches its own webhook once it reaches a terminal state. Split
/// out so this branch is unit-testable without a real `AppHandle`.
async fn resolve_diarization_start_result(
    pool: &sqlx::SqlitePool,
    meeting_id: &str,
    start_result: Result<(), String>,
) -> String {
    if let Err(e) = start_result {
        log_error!(
            "Failed to start diarization for meeting {}: {}",
            meeting_id,
            e
        );
        return dispatch_sync_diarization_outcome(pool, meeting_id, "failed").await;
    }

    // Spawned in the background -- run_diarization dispatches the webhook
    // itself once diarization reaches completed/failed.
    "pending".to_string()
}

/// The `diarization_status` of a meeting whose speakers come from the cloud job: `pending` until
/// the job's result is stored (`audio::cloud_speakers` then sets `completed`), so nothing starts
/// the on-device diarization and the status is never left empty.
async fn cloud_diarization_status(pool: &sqlx::SqlitePool, meeting_id: &str) -> String {
    if let Err(e) = MeetingsRepository::set_diarization_status(pool, meeting_id, "pending").await {
        log_error!("Failed to set diarization_status = pending for meeting {}: {}", meeting_id, e);
    }
    "pending".to_string()
}

#[tauri::command]
pub async fn api_save_transcript<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_title: String,
    transcripts: Vec<serde_json::Value>,
    folder_path: Option<String>,
    platform: Option<String>,
    started_at: Option<String>,
    ended_at: Option<String>,
    auth_token: Option<String>,
    // The meeting's summary language (its override, or the detected transcript language), resolved
    // by the frontend. Only a cloud job uses it: it goes up with the audio so the outcome is
    // written in it. None lets the model follow the transcript.
    summary_language: Option<String>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_transcript called for meeting: {}, transcripts: {}, folder_path: {:?}, platform: {:?}, started_at: {:?}, ended_at: {:?}, auth_token: {}",
        meeting_title,
        transcripts.len(),
        folder_path,
        platform,
        started_at,
        ended_at,
        auth_token.is_some()
    );

    // Log first transcript for debugging
    if let Some(first) = transcripts.first() {
        log_debug!(
            "First transcript data: {}",
            serde_json::to_string_pretty(first).unwrap_or_default()
        );
    }

    // Convert serde_json::Value to TranscriptSegment
    let transcripts_to_save: Vec<TranscriptSegment> = transcripts
        .into_iter()
        .map(serde_json::from_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| {
            log_error!("Failed to parse transcript segments: {}", e);
            format!("Invalid transcript data format: {}. Please check the data structure.", e)
        })?;

    // What the live transcriber knew about each line (confidence, least-certain word).
    let mut transcripts_to_save = transcripts_to_save;
    crate::audio::transcription::confidence::live_apply(&mut transcripts_to_save);
    for segment in transcripts_to_save.iter_mut() {
        crate::audio::transcription::confidence::sanitize(segment);
    }

    // Log parsed segments count and first segment details
    if let Some(first_seg) = transcripts_to_save.first() {
        log_debug!("First parsed segment: text='{}', audio_start_time={:?}, audio_end_time={:?}, duration={:?}",
                   first_seg.text.chars().take(50).collect::<String>(),
                   first_seg.audio_start_time,
                   first_seg.audio_end_time,
                   first_seg.duration);
    }

    let pool = state.db_manager.pool();

    // Now, call the repository with the correctly typed data.
    match TranscriptsRepository::save_transcript(
        pool,
        &meeting_title,
        &transcripts_to_save,
        folder_path.clone(),
        platform.clone(),
        started_at.clone(),
        ended_at.clone(),
    )
    .await
    {
        Ok(meeting_id) => {
            log_info!(
                "Successfully saved transcript and created meeting with id: {}",
                meeting_id
            );

            // Why the live transcriber stopped early, if it did (Transcription failed screen).
            crate::record_flow::failure::persist_pending(pool, &meeting_id).await;

            // The calendar event this take was started for (reminder Record, Home "Today").
            if let Some(link) = crate::audio::recording_extras::take_calendar_event() {
                if let Err(e) = link.store(pool, &meeting_id).await {
                    log_error!("Failed to link meeting {} to its calendar event: {}", meeting_id, e);
                }
                if let Some(folder) = folder_path.as_deref() {
                    crate::meeting_markdown::sync_metadata_calendar_event(folder, &link);
                }
            }

            crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;

            // Diarization always runs in the background (fire-and-forget, via
            // start_diarization's own spawn) so this response is never
            // blocked on it -- the transcript is available to the user
            // immediately, just without speakers until diarization catches
            // Skjald Cloud: a take that was only recorded goes up now. The job writes the
            // transcript and the outcome in the background (see `record_flow::cloud_process`);
            // a failure is stored on the meeting for the Processing screen.
            if crate::record_flow::cloud_process::should_start_after_save(pool, &meeting_id).await {
                if let Err(e) =
                    crate::record_flow::cloud_process::start_job(&app, &meeting_id, summary_language, None).await
                {
                    log_error!("Could not start the cloud job for {}: {}", meeting_id, e);
                }
            }

            // up. The transcription.completed webhook follows the same rule:
            // to an integration, diarization is part of "the transcription",
            // so it fires once diarization reaches a terminal state, not
            // here at save time.
            // A meeting Skjald Cloud is processing gets its speakers from the cloud result (matched
            // with the voice prints on this device), so the on-device diarization does not run for it.
            let diarization_status = if crate::record_flow::cloud_process::is_in_flight(&meeting_id) {
                cloud_diarization_status(pool, &meeting_id).await
            } else {
                start_diarization_or_dispatch_sync_outcome(&app, pool, &meeting_id).await
            };

            Ok(serde_json::json!({
                "status": "success",
                "message": "Transcript saved successfully",
                "meeting_id": meeting_id,
                "diarization_status": diarization_status
            }))
        }
        Err(e) => {
            log_error!(
                "Error saving transcript for meeting '{}': {}",
                meeting_title,
                e
            );
            Err(format!("Failed to save transcript: {}", e))
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptSegmentUpdate {
    pub id: String,
    pub text: String,
}

/// Persists user edits made to existing transcript segment text (e.g. from the
/// transcript editor). Structural changes (added/removed/reordered segments) are
/// not supported here -- only text corrections to segments that already exist.
#[tauri::command]
pub async fn api_update_transcript_segments<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    updates: Vec<TranscriptSegmentUpdate>,
) -> Result<(), String> {
    log_info!(
        "api_update_transcript_segments called with {} update(s)",
        updates.len()
    );

    let pool = state.db_manager.pool();

    let updates: Vec<(String, String)> = updates.into_iter().map(|u| (u.id, u.text)).collect();

    let meeting_ids = TranscriptsRepository::update_transcript_texts(pool, &updates)
        .await
        .map_err(|e| {
            log_error!("Failed to update transcript segments: {}", e);
            format!("Failed to update transcript segments: {}", e)
        })?;

    for meeting_id in &meeting_ids {
        crate::meeting_markdown::regenerate_meeting_markdown(pool, meeting_id).await;
    }

    Ok(())
}

#[derive(Debug, Serialize)]
pub struct SpeakerRenameResult {
    pub speaker_id: String,
    pub display_name: String,
    pub merged: bool,
}

/// Renames a diarized speaker; the new display name applies to every transcript
/// row referencing that speaker_id. A successful rename is treated as explicit
/// voice enrollment: it kicks off a background job that persists a voiceprint
/// sample for this speaker so future meetings can auto-match their voice.
///
/// If the new name matches another speaker already used in this meeting, this
/// is a merge instead: every segment moves to that existing speaker_id rather
/// than ending up with two same-named speakers in the meeting.
#[tauri::command]
pub async fn api_rename_speaker<R: Runtime>(
    app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    speaker_id: String,
    display_name: String,
    meeting_id: String,
) -> Result<SpeakerRenameResult, String> {
    log_info!(
        "api_rename_speaker called for speaker_id: {}, display_name: {}",
        speaker_id,
        display_name
    );

    if speaker_id == ME_SPEAKER_ID {
        return Err("The \"Me\" speaker cannot be renamed".to_string());
    }

    let trimmed = display_name.trim();
    let pool = state.db_manager.pool();

    let meeting_speakers = SpeakersRepository::get_speakers_for_meeting(pool, &meeting_id)
        .await
        .map_err(|e| {
            log_error!("Failed to load meeting speakers: {}", e);
            format!("Failed to load meeting speakers: {}", e)
        })?;

    let merge_target = meeting_speakers.into_iter().find(|s| {
        s.id != speaker_id
            && s.id != ME_SPEAKER_ID
            && s.display_name.trim().eq_ignore_ascii_case(trimmed)
    });

    if let Some(target) = merge_target {
        SpeakersRepository::reassign_all_meeting_transcripts(pool, &meeting_id, &speaker_id, &target.id)
            .await
            .map_err(|e| {
                log_error!("Failed to merge speaker {} into {}: {}", speaker_id, target.id, e);
                format!("Failed to merge speakers: {}", e)
            })?;

        crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;

        return Ok(SpeakerRenameResult {
            speaker_id: target.id,
            display_name: target.display_name,
            merged: true,
        });
    }

    let renamed = SpeakersRepository::rename_speaker(pool, &speaker_id, trimmed)
        .await
        .map_err(|e| {
            log_error!("Failed to rename speaker {}: {}", speaker_id, e);
            format!("Failed to rename speaker: {}", e)
        })?;

    if renamed {
        let enroll_speaker_id = speaker_id.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = voiceprint::enroll_speaker(app, meeting_id, enroll_speaker_id).await {
                log_error!("Voice enrollment failed: {}", e);
            }
        });
    }

    Ok(SpeakerRenameResult {
        speaker_id,
        display_name: trimmed.to_string(),
        merged: false,
    })
}

#[derive(Debug, Serialize)]
pub struct SpeakerReassignment {
    pub speaker_id: String,
    pub display_name: String,
}

/// Reassigns a single transcript segment to a different speaker, identified by
/// display name -- matching an existing speaker already used in this meeting
/// (case-insensitive) if one exists, or creating a brand-new speaker otherwise.
/// Unlike `api_rename_speaker`, this never renames an existing speaker and never
/// touches any other segment.
#[tauri::command]
pub async fn api_reassign_transcript_speaker<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    transcript_id: String,
    meeting_id: String,
    speaker_name: String,
) -> Result<SpeakerReassignment, String> {
    let trimmed = speaker_name.trim();
    if trimmed.is_empty() {
        return Err("Speaker name cannot be empty".to_string());
    }

    log_info!(
        "api_reassign_transcript_speaker called for transcript_id: {}, speaker_name: {}",
        transcript_id,
        trimmed
    );

    let pool = state.db_manager.pool();
    let new_id = format!("speaker-{}", Uuid::new_v4());

    let (speaker_id, display_name) = SpeakersRepository::find_or_create_speaker_and_reassign(
        pool,
        &meeting_id,
        &transcript_id,
        trimmed,
        &new_id,
    )
    .await
    .map_err(|e| {
        log_error!("Failed to reassign transcript speaker: {}", e);
        format!("Failed to reassign transcript speaker: {}", e)
    })?;

    crate::meeting_markdown::regenerate_meeting_markdown(pool, &meeting_id).await;

    Ok(SpeakerReassignment {
        speaker_id,
        display_name,
    })
}

/// Opens the meeting's recording folder in the system file explorer
#[tauri::command]
pub async fn open_meeting_folder<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    meeting_id: String,
) -> Result<(), String> {
    log_info!("open_meeting_folder called for meeting_id: {}", meeting_id);

    let pool = state.db_manager.pool();

    // Get meeting with folder_path
    let meeting: Option<MeetingModel> = sqlx::query_as(
        "SELECT id, title, created_at, updated_at, folder_path, platform, started_at, ended_at, diarization_status, tag FROM meetings WHERE id = ?",
    )
    .bind(&meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| format!("Database error: {}", e))?;

    match meeting {
        Some(m) => {
            if let Some(folder_path) = m.folder_path {
                log_info!("Opening meeting folder: {}", folder_path);

                // Verify folder exists
                let path = std::path::Path::new(&folder_path);
                if !path.exists() {
                    log_warn!("Folder path does not exist: {}", folder_path);
                    return Err(format!("Recording folder not found: {}", folder_path));
                }

                // Open folder based on OS
                #[cfg(target_os = "macos")]
                {
                    std::process::Command::new("open")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                #[cfg(target_os = "windows")]
                {
                    std::process::Command::new("explorer")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                #[cfg(target_os = "linux")]
                {
                    std::process::Command::new("xdg-open")
                        .arg(&folder_path)
                        .spawn()
                        .map_err(|e| format!("Failed to open folder: {}", e))?;
                }

                log_info!("Successfully opened folder: {}", folder_path);
                Ok(())
            } else {
                log_warn!("Meeting {} has no folder_path set", meeting_id);
                Err("Recording folder path not available for this meeting".to_string())
            }
        }
        None => {
            log_warn!("Meeting not found: {}", meeting_id);
            Err("Meeting not found".to_string())
        }
    }
}

// Simple test command to check backend connectivity
#[tauri::command]
pub async fn test_backend_connection<R: Runtime>(
    app: AppHandle<R>,
    auth_token: Option<String>,
) -> Result<String, String> {
    log_debug!("Testing backend connection...");

    let client = reqwest::Client::new();
    let server_url = get_server_address(&app).await?;

    log_debug!("Testing connection to: {}", server_url);

    let mut request = client.get(&format!("{}/docs", server_url));

    if let Some(token) = auth_token {
        request = request.header("Authorization", format!("Bearer {}", token));
    }

    match request.send().await {
        Ok(response) => {
            let status = response.status();
            log_debug!("Backend responded with status: {}", status);
            Ok(format!("Backend is reachable. Status: {}", status))
        }
        Err(e) => {
            let error_msg = format!("Failed to connect to backend: {}", e);
            log_debug!("{}", error_msg);
            Err(error_msg)
        }
    }
}

#[tauri::command]
pub async fn debug_backend_connection<R: Runtime>(app: AppHandle<R>) -> Result<String, String> {
    log_debug!("=== DEBUG: Testing backend connection ===");

    // Test 1: Check server address from store
    let server_url = match get_server_address(&app).await {
        Ok(url) => {
            log_debug!("✓ Server URL from store: {}", url);
            url
        }
        Err(e) => {
            log_error!("✗ Failed to get server URL: {}", e);
            return Err(format!("Failed to get server URL: {}", e));
        }
    };

    // Test 2: Make a simple HTTP request to the backend
    let client = reqwest::Client::new();
    let test_url = format!("{}/docs", server_url); // Try the docs endpoint which should be public

    log_debug!("Testing connection to: {}", test_url);

    match client.get(&test_url).send().await {
        Ok(response) => {
            let status = response.status();
            log_debug!("✓ Backend responded with status: {}", status);
            Ok(format!(
                "Backend connection successful! Status: {}, URL: {}",
                status, server_url
            ))
        }
        Err(e) => {
            log_error!("✗ Backend connection failed: {}", e);
            Err(format!("Backend connection failed: {}", e))
        }
    }
}

#[tauri::command]
pub async fn open_external_url<R: Runtime>(app: AppHandle<R>, url: String) -> Result<(), String> {
    // iOS forbids spawning subprocesses entirely, so the desktop `open`/`xdg-open`/`rundll32`
    // dispatch below is dead code there - UIApplication.open via the in-house web-auth plugin
    // is the replacement. See plugins/tauri-plugin-web-auth.
    #[cfg(target_os = "ios")]
    {
        tauri_plugin_web_auth::WebAuthExt::web_auth(&app)
            .open_url(url)
            .map_err(|e| format!("Failed to open URL: {}", e))
    }

    #[cfg(not(target_os = "ios"))]
    {
        let _ = &app;
        use std::process::Command;

        let result = if cfg!(target_os = "windows") {
            // NOTE: deliberately not `cmd /C start <url>` -- cmd.exe treats any
            // unescaped `&` in the command line as a command separator (even
            // for args without spaces, which Rust's Windows arg-quoting leaves
            // unquoted), silently truncating URLs with multiple query
            // parameters. rundll32 receives the URL as a raw process argument,
            // bypassing cmd.exe's parser entirely.
            Command::new("rundll32")
                .args(&["url.dll,FileProtocolHandler", &url])
                .output()
        } else if cfg!(target_os = "macos") {
            Command::new("open").arg(&url).output()
        } else {
            // Linux and other Unix-like systems
            Command::new("xdg-open").arg(&url).output()
        };

        match result {
            Ok(_) => Ok(()),
            Err(e) => Err(format!("Failed to open URL: {}", e)),
        }
    }
}

// ===== CUSTOM OPENAI API COMMANDS =====

/// Saves the custom OpenAI configuration
/// This configuration is stored as JSON and includes endpoint, apiKey, model, and optional parameters
#[tauri::command]
pub async fn api_save_custom_openai_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
    endpoint: String,
    api_key: Option<String>,
    model: String,
    max_tokens: Option<i32>,
    temperature: Option<f32>,
    top_p: Option<f32>,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_save_custom_openai_config called: endpoint='{}', model='{}'",
        &endpoint,
        &model
    );

    // Validate required fields
    if endpoint.trim().is_empty() {
        return Err("Endpoint URL is required".to_string());
    }
    if model.trim().is_empty() {
        return Err("Model name is required".to_string());
    }

    // Validate endpoint URL format
    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        return Err("Endpoint must start with http:// or https://".to_string());
    }

    // Validate optional numeric parameters
    if let Some(temp) = temperature {
        if !(0.0..=2.0).contains(&temp) {
            return Err("Temperature must be between 0.0 and 2.0".to_string());
        }
    }
    if let Some(top) = top_p {
        if !(0.0..=1.0).contains(&top) {
            return Err("Top P must be between 0.0 and 1.0".to_string());
        }
    }
    if let Some(tokens) = max_tokens {
        if tokens < 1 {
            return Err("Max tokens must be at least 1".to_string());
        }
    }

    let config = CustomOpenAIConfig {
        endpoint: endpoint.trim().to_string(),
        api_key: api_key.filter(|k| !k.trim().is_empty()),
        model: model.trim().to_string(),
        max_tokens,
        temperature,
        top_p,
    };

    let pool = state.db_manager.pool();

    match SettingsRepository::save_custom_openai_config(pool, &config).await {
        Ok(()) => {
            log_info!("✅ Successfully saved custom OpenAI config for endpoint: {}", config.endpoint);
            Ok(serde_json::json!({
                "status": "success",
                "message": "Custom OpenAI configuration saved successfully"
            }))
        }
        Err(e) => {
            log_error!("❌ Failed to save custom OpenAI config: {}", e);
            Err(format!("Failed to save custom OpenAI configuration: {}", e))
        }
    }
}

/// Gets the custom OpenAI configuration
#[tauri::command]
pub async fn api_get_custom_openai_config<R: Runtime>(
    _app: AppHandle<R>,
    state: tauri::State<'_, AppState>,
) -> Result<Option<CustomOpenAIConfig>, String> {
    log_info!("api_get_custom_openai_config called");

    let pool = state.db_manager.pool();

    match SettingsRepository::get_custom_openai_config(pool).await {
        Ok(config) => {
            if let Some(ref c) = config {
                log_info!("✅ Found custom OpenAI config: endpoint='{}', model='{}'",
                    c.endpoint, c.model);
            } else {
                log_info!("No custom OpenAI config found");
            }
            Ok(config)
        }
        Err(e) => {
            log_error!("❌ Failed to get custom OpenAI config: {}", e);
            Err(format!("Failed to get custom OpenAI configuration: {}", e))
        }
    }
}

/// Tests the connection to a custom OpenAI-compatible endpoint
/// Makes a minimal request to verify the endpoint is reachable and responds correctly
#[tauri::command]
pub async fn api_test_custom_openai_connection<R: Runtime>(
    _app: AppHandle<R>,
    endpoint: String,
    api_key: Option<String>,
    model: String,
) -> Result<serde_json::Value, String> {
    log_info!(
        "api_test_custom_openai_connection called: endpoint='{}', model='{}'",
        &endpoint,
        &model
    );

    // Validate endpoint URL format
    if !endpoint.starts_with("http://") && !endpoint.starts_with("https://") {
        return Err("Endpoint must start with http:// or https://".to_string());
    }

    // Build the URL - append /chat/completions to the base endpoint
    let url = format!("{}/chat/completions", endpoint.trim_end_matches('/'));

    // Create a minimal test request
    let test_request = serde_json::json!({
        "model": model,
        "messages": [
            {
                "role": "user",
                "content": "Hi"
            }
        ],
        "max_tokens": 5
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| format!("Failed to create HTTP client: {}", e))?;

    let mut request = client
        .post(&url)
        .header("Content-Type", "application/json")
        .json(&test_request);

    // Add authorization if API key provided
    if let Some(key) = api_key.filter(|k| !k.trim().is_empty()) {
        request = request.header("Authorization", format!("Bearer {}", key));
    }

    match request.send().await {
        Ok(response) => {
            let status = response.status();
            let response_text = response.text().await.unwrap_or_default();

            if status.is_success() {
                // Parse response as JSON to verify it's a valid OpenAI-compatible response
                match serde_json::from_str::<serde_json::Value>(&response_text) {
                    Ok(json) => {
                        // Verify the response has the expected OpenAI structure
                        if let Some(choices) = json.get("choices") {
                            if let Some(choices_array) = choices.as_array() {
                                if !choices_array.is_empty() {
                                    // Verify the first choice has the required message structure
                                    if let Some(first_choice) = choices_array.get(0) {
                                        // Check if message.content field exists (can be empty string)
                                        let has_message_structure = first_choice
                                            .get("message")
                                            .and_then(|m| {
                                                m.get("content")
                                                .or_else(|| m.get("reasoning_content"))
                                            })
                                            .is_some();

                                        if has_message_structure {
                                            log_info!("✅ Custom OpenAI connection test successful - response validated");
                                            return Ok(serde_json::json!({
                                                "status": "success",
                                                "message": "Connection successful and response validated",
                                                "http_status": status.as_u16()
                                            }));
                                        }
                                    }
                                }
                            }
                        }

                        // Response was 200 but doesn't match OpenAI format
                        log_warn!("⚠️ Endpoint returned 200 but response doesn't match OpenAI format: {}", response_text);
                        Err("Endpoint is reachable but doesn't appear to be OpenAI-compatible. Response is missing 'choices' array or 'message.content' / 'message.reasoning_content' field.".to_string())
                    }
                    Err(e) => {
                        log_warn!("⚠️ Endpoint returned 200 but response is not valid JSON: {}", e);
                        Err(format!("Endpoint is reachable but returned invalid JSON: {}. Response: {}", e, response_text))
                    }
                }
            } else {
                log_warn!("⚠️ Custom OpenAI connection test failed with status {}: {}", status, response_text);
                Err(format!("Connection failed with status {}: {}", status, response_text))
            }
        }
        Err(e) => {
            log_error!("❌ Custom OpenAI connection test failed: {}", e);
            if e.is_timeout() {
                Err("Connection timed out. Please check the endpoint URL.".to_string())
            } else if e.is_connect() {
                Err("Could not connect to endpoint. Please verify the URL is correct and the server is running.".to_string())
            } else {
                Err(format!("Connection failed: {}", e))
            }
        }
    }
}

#[cfg(test)]
mod diarization_sync_outcome_tests {
    use super::*;
    use crate::database::repositories::webhook::WebhooksRepository;
    use crate::test_support::{test_pool, TestReceiver};

    async fn create_webhook(pool: &sqlx::SqlitePool, url: &str) {
        WebhooksRepository::create(
            pool,
            url,
            None,
            &["transcription.completed".to_string()],
            "metadata_only",
        )
        .await
        .unwrap();
    }

    async fn insert_meeting(pool: &sqlx::SqlitePool, id: &str) {
        let now = chrono::Utc::now();
        sqlx::query(
            "INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind("Test meeting")
        .bind(now)
        .bind(now)
        .bind(Option::<String>::None)
        .execute(pool)
        .await
        .unwrap();
    }

    async fn diarization_status_of(pool: &sqlx::SqlitePool, id: &str) -> String {
        let row: (String,) =
            sqlx::query_as("SELECT diarization_status FROM meetings WHERE id = ?")
                .bind(id)
                .fetch_one(pool)
                .await
                .unwrap();
        row.0
    }

    #[tokio::test]
    async fn dispatch_sync_outcome_persists_status_and_dispatches_webhook() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url).await;
        insert_meeting(&pool, "meeting-1").await;

        let status = dispatch_sync_diarization_outcome(&pool, "meeting-1", "unavailable").await;

        assert_eq!(status, "unavailable");
        assert_eq!(diarization_status_of(&pool, "meeting-1").await, "unavailable");
        receiver.wait_for(1, std::time::Duration::from_secs(2)).await;
        let body: serde_json::Value =
            serde_json::from_str(&receiver.captured()[0].body).unwrap();
        assert_eq!(body["diarization_status"], "unavailable");
    }

    #[tokio::test]
    async fn start_result_ok_resolves_pending_without_touching_db_or_webhook() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url).await;
        insert_meeting(&pool, "meeting-2").await;

        let status = resolve_diarization_start_result(&pool, "meeting-2", Ok(())).await;

        assert_eq!(status, "pending");
        // The background job (run_diarization) owns this meeting's status and
        // webhook from here -- resolve_diarization_start_result must not race it.
        assert_eq!(diarization_status_of(&pool, "meeting-2").await, "pending");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(receiver.captured().is_empty());
    }

    #[tokio::test]
    async fn start_result_err_resolves_failed_and_dispatches_webhook() {
        let pool = test_pool().await;
        let receiver = TestReceiver::start().await;
        create_webhook(&pool, &receiver.url).await;
        insert_meeting(&pool, "meeting-3").await;

        let status = resolve_diarization_start_result(
            &pool,
            "meeting-3",
            Err("Diarization already in progress for another meeting".to_string()),
        )
        .await;

        assert_eq!(status, "failed");
        assert_eq!(diarization_status_of(&pool, "meeting-3").await, "failed");
        receiver.wait_for(1, std::time::Duration::from_secs(2)).await;
        let body: serde_json::Value =
            serde_json::from_str(&receiver.captured()[0].body).unwrap();
        assert_eq!(body["diarization_status"], "failed");
    }
}
