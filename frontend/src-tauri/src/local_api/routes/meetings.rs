use crate::database::models::{MeetingModel, SummaryProcess, Transcript};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::database::repositories::summary::SummaryProcessesRepository;
use crate::local_api::error::ApiError;
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

fn default_limit() -> i64 {
    50
}

#[derive(Deserialize)]
pub struct PageParams {
    #[serde(default = "default_limit")]
    pub limit: i64,
    #[serde(default)]
    pub offset: i64,
}

#[derive(Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
}

/// Unauthenticated liveness check (see `server.rs` — this route sits outside
/// the auth-gated router group).
pub async fn health_check() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

#[derive(Serialize)]
pub struct PaginatedMeetings {
    pub meetings: Vec<MeetingModel>,
    pub total: i64,
}

pub async fn list_meetings(
    State(pool): State<SqlitePool>,
    Query(params): Query<PageParams>,
) -> Result<Json<PaginatedMeetings>, ApiError> {
    let (meetings, total) =
        MeetingsRepository::get_meetings_paginated(&pool, params.limit, params.offset).await?;

    Ok(Json(PaginatedMeetings { meetings, total }))
}

pub async fn get_meeting(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
) -> Result<Json<MeetingModel>, ApiError> {
    let meeting = MeetingsRepository::get_meeting_metadata(&pool, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(meeting))
}

#[derive(Serialize)]
pub struct PaginatedTranscript {
    pub transcripts: Vec<Transcript>,
    pub total: i64,
}

pub async fn get_meeting_transcript(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
    Query(params): Query<PageParams>,
) -> Result<Json<PaginatedTranscript>, ApiError> {
    // 404 up front if the meeting itself doesn't exist, rather than returning
    // an empty transcript list indistinguishable from "meeting has no speech yet".
    MeetingsRepository::get_meeting_metadata(&pool, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let (transcripts, total) = MeetingsRepository::get_meeting_transcripts_paginated(
        &pool,
        &id,
        params.limit,
        params.offset,
    )
    .await?;

    Ok(Json(PaginatedTranscript { transcripts, total }))
}

pub async fn get_meeting_summary(
    State(pool): State<SqlitePool>,
    Path(id): Path<String>,
) -> Result<Json<SummaryProcess>, ApiError> {
    let summary = SummaryProcessesRepository::get_summary_data(&pool, &id)
        .await?
        .ok_or(ApiError::NotFound)?;

    Ok(Json(summary))
}
