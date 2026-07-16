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
