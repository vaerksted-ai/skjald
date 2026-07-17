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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::{middleware, routing::get, Router};
    use tower::ServiceExt;

    const CORRECT_KEY: &str = "sk_local_correct_key";

    async fn protected_router(pool: SqlitePool, configure_key: bool) -> Router {
        if configure_key {
            LocalApiSettingsRepository::set_hashed_key(&pool, &hash_api_key(CORRECT_KEY))
                .await
                .unwrap();
        }

        Router::new()
            .route("/protected", get(|| async { "ok" }))
            .route_layer(middleware::from_fn_with_state(pool.clone(), require_api_key))
            .with_state(pool)
    }

    fn request(auth_header: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder().uri("/protected");
        if let Some(value) = auth_header {
            builder = builder.header(AUTHORIZATION, value);
        }
        builder.body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn rejects_missing_authorization_header() {
        let app = protected_router(test_pool().await, true).await;
        let res = app.oneshot(request(None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn rejects_header_without_bearer_prefix() {
        let app = protected_router(test_pool().await, true).await;
        let res = app.oneshot(request(Some(CORRECT_KEY))).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn rejects_wrong_key() {
        let app = protected_router(test_pool().await, true).await;
        let res = app
            .oneshot(request(Some("Bearer sk_local_wrong_key")))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn rejects_when_no_key_is_configured_yet() {
        let app = protected_router(test_pool().await, false).await;
        let res = app
            .oneshot(request(Some("Bearer sk_local_anything")))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn accepts_correct_key() {
        let app = protected_router(test_pool().await, true).await;
        let res = app
            .oneshot(request(Some(&format!("Bearer {CORRECT_KEY}"))))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
