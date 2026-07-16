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

/// Binds and serves the loopback-only local API in a background task, returning
/// a `CancellationToken` the caller uses to stop it (see `state.rs`).
pub fn spawn(pool: SqlitePool, port: u16) -> CancellationToken {
    let cancel = CancellationToken::new();
    let cancel_for_task = cancel.clone();
    let router = build_router(pool);

    tauri::async_runtime::spawn(async move {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(e) => {
                log::error!("Failed to bind local API server to {}: {}", addr, e);
                return;
            }
        };

        log::info!("Local API server listening on {}", addr);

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

    cancel
}
