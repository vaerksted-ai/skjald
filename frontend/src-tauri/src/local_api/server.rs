use crate::local_api::auth::require_api_key;
use crate::local_api::rate_limit::{rate_limit, RateLimiterState};
use crate::local_api::routes::meetings;
use axum::{middleware, routing::get, Router};
use sqlx::SqlitePool;
use std::net::SocketAddr;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tower_http::cors::CorsLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

const RATE_LIMIT_PER_MINUTE: u32 = 120;

fn build_router(pool: SqlitePool) -> Router {
    let limiter = RateLimiterState::new(RATE_LIMIT_PER_MINUTE, 60);

    // Auth applies only to these routes (`route_layer` only covers routes
    // already added to *this* router, so `/api/v1/health` below stays open).
    let protected = Router::new()
        .route("/api/v1/meetings", get(meetings::list_meetings))
        .route("/api/v1/meetings/:id", get(meetings::get_meeting))
        .route(
            "/api/v1/meetings/:id/transcript",
            get(meetings::get_meeting_transcript),
        )
        .route(
            "/api/v1/meetings/:id/summary",
            get(meetings::get_meeting_summary),
        )
        .route_layer(middleware::from_fn_with_state(pool.clone(), require_api_key));

    Router::new()
        .route("/api/v1/health", get(meetings::health_check))
        .merge(protected)
        .route_layer(middleware::from_fn_with_state(limiter, rate_limit))
        .layer(CorsLayer::permissive())
        .layer(TimeoutLayer::new(Duration::from_secs(10)))
        .layer(TraceLayer::new_for_http())
        .with_state(pool)
}

/// Binds the loopback-only local API server, then serves it in a background
/// task. Binding happens *before* returning so callers (and
/// `LocalApiRuntimeState`) only ever consider the server "running" once the
/// port is actually held — e.g. a port already in use by another process
/// surfaces as an `Err` here instead of the caller finding out only when a
/// request later fails to connect.
///
/// Returns the `CancellationToken` used to stop the server and the task's
/// `JoinHandle`, which the caller should await after cancelling to know the
/// port has actually been released before rebinding it.
pub async fn spawn(
    pool: SqlitePool,
    port: u16,
) -> std::io::Result<(CancellationToken, tauri::async_runtime::JoinHandle<()>)> {
    let cancel = CancellationToken::new();
    let cancel_for_task = cancel.clone();
    let router = build_router(pool);

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
        log::error!("Failed to bind local API server to {}: {}", addr, e);
        e
    })?;

    log::info!("Local API server listening on {}", addr);

    let handle = tauri::async_runtime::spawn(async move {
        let result = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                cancel_for_task.cancelled().await;
            })
            .await;

        if let Err(e) = result {
            log::error!("Local API server error: {}", e);
        }

        log::info!("Local API server stopped");
    });

    Ok((cancel, handle))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::repositories::local_api_settings::LocalApiSettingsRepository;
    use crate::local_api::key::hash_api_key;
    use crate::test_support::test_pool;
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    const TEST_KEY: &str = "sk_local_test_key";

    async fn authed_pool() -> SqlitePool {
        let pool = test_pool().await;
        LocalApiSettingsRepository::set_hashed_key(&pool, &hash_api_key(TEST_KEY))
            .await
            .unwrap();
        pool
    }

    async fn insert_meeting(pool: &SqlitePool, id: &str, title: &str, created_at: &str) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, ?, ?)")
            .bind(id)
            .bind(title)
            .bind(created_at)
            .bind(created_at)
            .execute(pool)
            .await
            .unwrap();
    }

    fn get(uri: &str, bearer: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder().uri(uri).method("GET");
        if let Some(token) = bearer {
            builder = builder.header("Authorization", format!("Bearer {token}"));
        }
        builder.body(Body::empty()).unwrap()
    }

    async fn body_json(res: axum::response::Response) -> serde_json::Value {
        let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn health_check_is_unauthenticated() {
        let app = build_router(test_pool().await);
        let res = app.oneshot(get("/api/v1/health", None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let json = body_json(res).await;
        assert_eq!(json["status"], "ok");
    }

    #[tokio::test]
    async fn meetings_requires_auth() {
        let app = build_router(authed_pool().await);
        let res = app.oneshot(get("/api/v1/meetings", None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn meetings_rejects_wrong_key() {
        let app = build_router(authed_pool().await);
        let res = app
            .oneshot(get("/api/v1/meetings", Some("sk_local_wrong")))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn lists_meetings_paginated_newest_first() {
        let pool = authed_pool().await;
        insert_meeting(&pool, "meeting-1", "First", "2026-01-01T00:00:00Z").await;
        insert_meeting(&pool, "meeting-2", "Second", "2026-01-02T00:00:00Z").await;

        let app = build_router(pool);
        let res = app
            .oneshot(get("/api/v1/meetings?limit=10", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let json = body_json(res).await;
        assert_eq!(json["total"], 2);
        assert_eq!(json["meetings"][0]["id"], "meeting-2");
        assert_eq!(json["meetings"][1]["id"], "meeting-1");
    }

    #[tokio::test]
    async fn get_meeting_by_id_ok_and_404() {
        let pool = authed_pool().await;
        insert_meeting(&pool, "meeting-1", "First", "2026-01-01T00:00:00Z").await;
        let app = build_router(pool);

        let res = app
            .clone()
            .oneshot(get("/api/v1/meetings/meeting-1", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let json = body_json(res).await;
        assert_eq!(json["id"], "meeting-1");
        assert_eq!(json["title"], "First");

        let res = app
            .oneshot(get("/api/v1/meetings/does-not-exist", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn transcript_endpoint_paginated_and_404_for_missing_meeting() {
        let pool = authed_pool().await;
        insert_meeting(&pool, "meeting-1", "First", "2026-01-01T00:00:00Z").await;
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind("t1")
        .bind("meeting-1")
        .bind("hello world")
        .bind("2026-01-01T00:00:01Z")
        .bind(0.0)
        .bind(1.0)
        .bind(1.0)
        .execute(&pool)
        .await
        .unwrap();

        let app = build_router(pool.clone());
        let res = app
            .oneshot(get(
                "/api/v1/meetings/meeting-1/transcript",
                Some(TEST_KEY),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let json = body_json(res).await;
        assert_eq!(json["total"], 1);
        assert_eq!(json["transcripts"][0]["transcript"], "hello world");

        let app = build_router(pool);
        let res = app
            .oneshot(get("/api/v1/meetings/missing/transcript", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn summary_endpoint_404_when_absent_then_ok_when_present() {
        let pool = authed_pool().await;
        insert_meeting(&pool, "meeting-1", "First", "2026-01-01T00:00:00Z").await;

        let app = build_router(pool.clone());
        let res = app
            .oneshot(get("/api/v1/meetings/meeting-1/summary", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        sqlx::query(
            "INSERT INTO summary_processes (meeting_id, status, created_at, updated_at) VALUES (?, 'completed', ?, ?)",
        )
        .bind("meeting-1")
        .bind("2026-01-01T00:00:00Z")
        .bind("2026-01-01T00:00:00Z")
        .execute(&pool)
        .await
        .unwrap();

        let app = build_router(pool);
        let res = app
            .oneshot(get("/api/v1/meetings/meeting-1/summary", Some(TEST_KEY)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let json = body_json(res).await;
        assert_eq!(json["status"], "completed");
    }

    #[tokio::test]
    async fn rate_limit_enforced_after_120_requests_in_the_window() {
        let app = build_router(test_pool().await);

        for i in 0..RATE_LIMIT_PER_MINUTE {
            let res = app
                .clone()
                .oneshot(get("/api/v1/health", None))
                .await
                .unwrap();
            assert_eq!(res.status(), StatusCode::OK, "request {i} should succeed");
        }

        let res = app.oneshot(get("/api/v1/health", None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    }
}
