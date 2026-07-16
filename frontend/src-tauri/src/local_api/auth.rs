use crate::database::repositories::local_api_settings::LocalApiSettingsRepository;
use crate::local_api::error::ApiError;
use crate::local_api::key::hash_api_key;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::Response;
use sqlx::SqlitePool;
use subtle::ConstantTimeEq;

/// Runs before every protected route (wired via `Router::route_layer` in
/// `server.rs`), so no future route can accidentally skip authentication.
pub async fn require_api_key(
    State(pool): State<SqlitePool>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let provided = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or(ApiError::Unauthorized)?;

    let settings = LocalApiSettingsRepository::get(&pool)
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let stored_hash = settings.hashed_api_key.ok_or(ApiError::Unauthorized)?;
    let provided_hash = hash_api_key(provided);

    let matches = provided_hash
        .as_bytes()
        .ct_eq(stored_hash.as_bytes())
        .unwrap_u8()
        == 1;

    if !matches {
        return Err(ApiError::Unauthorized);
    }

    Ok(next.run(req).await)
}
