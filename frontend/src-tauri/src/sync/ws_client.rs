//! Persistent WS connection to `GET /sync/ws` (vaerksted-auth-and-sync M4,
//! design doc §9): once a valid device cert exists, catch up via
//! `GET /sync/pull?since=<watermark>`, then consume live pushes from other
//! devices under the same identity, applying each with per-field LWW
//! (`sync::engine::apply_incoming_blob`). Reconnects with backoff on drop,
//! per design doc's reconnect/catch-up step.
//!
//! **Push-only from the server** -- this client never sends an application
//! message over the socket once connected (design doc: "you never send
//! anything over this socket"), including not replying to WS-protocol-level
//! pings with pongs. `tokio-tungstenite`'s `WebSocketStream` does not do
//! this automatically; if a real deployment's relay requires pong replies to
//! keep idle connections alive, add that here -- not attempted in this pass,
//! since the design doc's contract is explicit that the client is a pure
//! consumer.
//!
//! **Hard invariant, same as `outbox_worker`:** this only ever gates sync.
//! A missing/expired cert, a failed pull, or a dropped connection is logged
//! and retried -- never surfaced anywhere that could block local editing.

use crate::database::repositories::sync_watermark::SyncWatermarkRepository;
use crate::identity::keypair;
use crate::sync::engine::{apply_incoming_blob, valid_local_cert};
use crate::sync::relay_client::{vaerksted_sync_ws_url, SyncBlob, SyncRelayClient, WsIncomingMessage};
use ed25519_dalek::SigningKey;
use futures_util::StreamExt;
use sqlx::SqlitePool;
use std::time::Duration;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

/// Re-checked at this cadence while sync isn't available yet (no cert / cert
/// expired) -- cheap, so a short interval is fine and gets the WS connected
/// promptly once `enable_sync` or the renewal worker produces a valid cert.
const NOT_READY_RECHECK_SECS: u64 = 30;
const RECONNECT_BASE_SECS: u64 = 5;
const RECONNECT_MAX_SECS: u64 = 120;

/// Spawns the WS client loop. Fire-and-forget, same lifecycle pattern as
/// `sync::outbox_worker::spawn` / `sync::renewal::spawn`.
pub fn spawn(pool: SqlitePool) {
    tauri::async_runtime::spawn(async move {
        let mut backoff_secs = RECONNECT_BASE_SECS;
        loop {
            match run_once(&pool).await {
                RunOutcome::NotReady => {
                    tokio::time::sleep(Duration::from_secs(NOT_READY_RECHECK_SECS)).await;
                    backoff_secs = RECONNECT_BASE_SECS;
                }
                RunOutcome::Disconnected => {
                    tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                    backoff_secs = (backoff_secs * 2).min(RECONNECT_MAX_SECS);
                }
            }
        }
    });
}

enum RunOutcome {
    /// No valid cert -- sync unavailable, nothing attempted.
    NotReady,
    /// Had a valid cert and (at minimum) attempted to connect, but is no
    /// longer connected (pull failed, connect failed, or the socket closed).
    Disconnected,
}

async fn run_once(pool: &SqlitePool) -> RunOutcome {
    let Some(cert) = valid_local_cert(pool).await else {
        return RunOutcome::NotReady;
    };

    let signing_key = match keypair::load_or_generate_signing_key() {
        Ok(key) => key,
        Err(e) => {
            log::warn!("sync ws: failed to load device identity key: {}", e);
            return RunOutcome::NotReady;
        }
    };

    // Design doc step 4: catch up via pull *before* consuming live messages.
    if let Err(e) = pull_catch_up(pool, &cert, &signing_key).await {
        log::warn!("sync ws: pull catch-up failed, will retry: {}", e);
        return RunOutcome::Disconnected;
    }

    let relay = SyncRelayClient::new();
    let auth_headers = match relay.ws_auth_headers(&cert, &signing_key).await {
        Ok(headers) => headers,
        Err(e) => {
            log::warn!("sync ws: failed to obtain auth headers for WS upgrade: {}", e);
            return RunOutcome::Disconnected;
        }
    };

    let ws_url = vaerksted_sync_ws_url();
    let mut request = match ws_url.as_str().into_client_request() {
        Ok(request) => request,
        Err(e) => {
            log::warn!("sync ws: failed to build WS upgrade request for {}: {}", ws_url, e);
            return RunOutcome::Disconnected;
        }
    };

    {
        let headers = request.headers_mut();
        for (name, value) in [
            ("X-Device-Cert", auth_headers.device_cert_json.as_str()),
            ("X-Nonce", auth_headers.nonce.as_str()),
            ("X-Timestamp", &auth_headers.timestamp.to_string()),
            ("X-Signature", auth_headers.signature.as_str()),
        ] {
            match HeaderValue::from_str(value) {
                Ok(header_value) => {
                    headers.insert(name, header_value);
                }
                Err(e) => {
                    log::warn!("sync ws: failed to build header {}: {}", name, e);
                    return RunOutcome::Disconnected;
                }
            }
        }
    }

    let mut ws_stream = match tokio_tungstenite::connect_async(request).await {
        Ok((stream, _response)) => stream,
        Err(e) => {
            log::warn!("sync ws: connection to {} failed: {}", ws_url, e);
            return RunOutcome::Disconnected;
        }
    };

    log::info!("sync ws: connected to {}", ws_url);

    while let Some(message) = ws_stream.next().await {
        match message {
            Ok(Message::Text(text)) => match serde_json::from_str::<WsIncomingMessage>(text.as_str()) {
                Ok(envelope) => apply_and_advance(pool, envelope.blob).await,
                Err(e) => log::warn!("sync ws: failed to parse incoming message as a sync blob: {}", e),
            },
            Ok(Message::Close(frame)) => {
                log::info!("sync ws: server closed the connection: {:?}", frame);
                break;
            }
            // Ping/Pong/Binary/Frame -- nothing to do; this client never
            // sends anything back (see module doc comment).
            Ok(_) => {}
            Err(e) => {
                log::warn!("sync ws: read error, reconnecting: {}", e);
                break;
            }
        }
    }

    RunOutcome::Disconnected
}

/// `GET /sync/pull?since=<last_server_seq>` and applies every returned blob
/// in order, advancing the watermark as it goes.
async fn pull_catch_up(pool: &SqlitePool, cert: &crate::database::models::DeviceCert, signing_key: &SigningKey) -> Result<(), String> {
    let watermark = SyncWatermarkRepository::get(pool).await.map_err(|e| e.to_string())?;

    let relay = SyncRelayClient::new();
    let blobs = relay
        .pull(cert, signing_key, watermark.last_server_seq)
        .await
        .map_err(|e| e.to_string())?;

    let count = blobs.len();
    for blob in blobs {
        apply_and_advance(pool, blob).await;
    }
    if count > 0 {
        log::info!("sync ws: pull catch-up applied {} blob(s)", count);
    }

    Ok(())
}

/// Applies one incoming blob (from either the pull catch-up or a live WS
/// message) and advances the watermark, guarding against reprocessing
/// anything already covered by a higher watermark -- design doc step 4's
/// explicit note about overlap between the pull catch-up and the first live
/// WS messages. Errors are logged and swallowed: per the hard invariant,
/// nothing here may propagate into a failure the caller would treat as
/// fatal to local functionality.
async fn apply_and_advance(pool: &SqlitePool, blob: SyncBlob) {
    let watermark = match SyncWatermarkRepository::get(pool).await {
        Ok(watermark) => watermark,
        Err(e) => {
            log::warn!("sync ws: failed to load watermark before applying blob {}: {}", blob.id, e);
            return;
        }
    };

    if blob.server_seq <= watermark.last_server_seq {
        // Already applied via an earlier pull/live message -- overlap guard.
        return;
    }

    if let Err(e) = apply_incoming_blob(pool, &blob).await {
        log::warn!(
            "sync ws: failed to apply incoming blob {} (meeting {}, field {}): {}",
            blob.id, blob.meeting_id, blob.field, e
        );
        // Still advance the watermark below -- a permanent local DB error
        // retrying the same blob forever would just repeat, and the field
        // is still recoverable via a future edit or a fresh pull; losing one
        // field update to a local write error is preferable to the WS
        // client getting stuck reprocessing it indefinitely.
    }

    if let Err(e) = SyncWatermarkRepository::advance_last_server_seq(pool, blob.server_seq).await {
        log::warn!("sync ws: failed to advance watermark past {}: {}", blob.server_seq, e);
    }
}
