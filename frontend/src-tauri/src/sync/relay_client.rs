//! HTTP client for vaerksted-sync's public API (design doc §9;
//! `maskin/apps/vaerksted-sync`, M4's server half). Distinct from
//! `sync::client::SyncClient`, which talks to vaerksted-**auth** (identities,
//! devices) -- this module talks to vaerksted-**sync** (push/pull/ws) and
//! authenticates every call via the challenge-response device-cert handshake
//! (design doc §6 step 4) rather than a bearer session token.

use crate::database::models::DeviceCert;
use crate::sync::challenge;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// vaerksted-sync's base URL. Same "hardcoded placeholder, needs real config
/// before shipping" caveat as `sync::client::DEFAULT_VAERKSTED_AUTH_BASE_URL`
/// -- overridable via `VAERKSTED_SYNC_BASE_URL` for tests and local
/// development against a self-hosted relay.
pub const DEFAULT_VAERKSTED_SYNC_BASE_URL: &str = "https://sync.vaerksted.ai";

pub fn vaerksted_sync_base_url() -> String {
    std::env::var("VAERKSTED_SYNC_BASE_URL").unwrap_or_else(|_| DEFAULT_VAERKSTED_SYNC_BASE_URL.to_string())
}

/// The `GET /sync/ws` URL, derived from the base HTTP(S) URL by swapping the
/// scheme to `ws`/`wss` -- vaerksted-sync serves the WS upgrade on the same
/// host, per design doc §9.
pub fn vaerksted_sync_ws_url() -> String {
    let base = vaerksted_sync_base_url();
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{}", rest)
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{}", rest)
    } else {
        // Already scheme-less or some other scheme -- pass through unchanged
        // rather than guessing.
        base
    };
    format!("{}/sync/ws", ws_base.trim_end_matches('/'))
}

#[derive(Debug)]
pub enum RelayError {
    Network(String),
    Api { status: u16, message: String },
    Decode(String),
}

impl fmt::Display for RelayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RelayError::Network(msg) => write!(f, "network error: {}", msg),
            RelayError::Api { status, message } => write!(f, "vaerksted-sync returned {}: {}", status, message),
            RelayError::Decode(msg) => write!(f, "failed to decode response: {}", msg),
        }
    }
}

impl std::error::Error for RelayError {}

impl From<RelayError> for String {
    fn from(err: RelayError) -> Self {
        err.to_string()
    }
}

#[derive(Debug, Deserialize)]
struct ChallengeResponse {
    nonce: String,
    timestamp: i64,
}

/// Wire shape for a single sync blob -- identical on `POST /sync/push`'s
/// response, each element of `GET /sync/pull`'s response array, and each
/// message the WS stream pushes (design doc "the exact wire contract").
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncBlob {
    pub id: String,
    pub device_id: String,
    pub identity_id: String,
    pub meeting_id: String,
    pub field: String,
    pub logical_clock: i64,
    pub payload: String,
    pub server_seq: i64,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
struct PushRequest<'a> {
    meeting_id: &'a str,
    field: &'a str,
    logical_clock: i64,
    payload: &'a str,
}

/// `GET /sync/pull`'s actual response envelope -- the route wraps its array
/// in `{"blobs": [...]}`, not a bare array (see
/// `maskin/apps/vaerksted-sync/src/routes/pull.ts`). Unwrapped immediately in
/// `pull()` below so every other caller in this module still works with a
/// plain `Vec<SyncBlob>`.
#[derive(Debug, Deserialize)]
struct PullResponse {
    blobs: Vec<SyncBlob>,
}

/// Shape of every message the server pushes over `GET /sync/ws` -- wrapped
/// as `{"type":"sync_blob","blob":{...}}`, not a bare blob (see
/// `maskin/apps/vaerksted-sync/src/lib/ws-registry.ts`'s `fanOut()`, which
/// calls `JSON.stringify({ type: 'sync_blob', blob: wireRow })`). Parsed by
/// `ws_client.rs`, which extracts `.blob` before handing it to
/// `sync::engine::apply_incoming_blob` -- everything downstream of that point
/// still deals in a plain `SyncBlob`, same as the pull path.
#[derive(Debug, Deserialize)]
pub struct WsIncomingMessage {
    #[serde(rename = "type")]
    pub message_type: String,
    pub blob: SyncBlob,
}

/// The four auth headers required on every vaerksted-sync request (design
/// doc "Auth (challenge-response, device-cert)").
pub struct AuthHeaders {
    pub device_cert_json: String,
    pub nonce: String,
    pub timestamp: i64,
    pub signature: String,
}

pub struct SyncRelayClient {
    http: reqwest::Client,
    base_url: String,
}

impl Default for SyncRelayClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncRelayClient {
    pub fn new() -> Self {
        Self::with_base_url(vaerksted_sync_base_url())
    }

    /// Exposed for tests, which point this at a local `mockito` server.
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("Failed to build vaerksted-sync HTTP client"),
            base_url: base_url.into(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// `POST /auth/challenge` -- no auth required (this call is what
    /// *produces* the material the next call authenticates with).
    async fn fetch_challenge(&self) -> Result<(String, i64), RelayError> {
        let url = format!("{}/auth/challenge", self.base_url);
        let response = self
            .http
            .post(&url)
            .send()
            .await
            .map_err(|e| RelayError::Network(e.to_string()))?;
        let challenge: ChallengeResponse = Self::parse_response(response).await?;
        Ok((challenge.nonce, challenge.timestamp))
    }

    /// Fetches a fresh challenge and signs it, producing the four headers
    /// every authenticated request needs. A fresh challenge is fetched for
    /// every call (push, pull, and each WS (re)connect) rather than cached --
    /// nonces are meant to be single-use.
    async fn auth_headers(&self, cert: &DeviceCert, signing_key: &SigningKey) -> Result<AuthHeaders, RelayError> {
        let (nonce, timestamp) = self.fetch_challenge().await?;
        let signature = challenge::sign_challenge(signing_key, &nonce, timestamp);
        let device_cert_json = serde_json::to_string(cert).map_err(|e| RelayError::Decode(e.to_string()))?;
        Ok(AuthHeaders {
            device_cert_json,
            nonce,
            timestamp,
            signature,
        })
    }

    fn apply_auth_headers(
        builder: reqwest::RequestBuilder,
        headers: &AuthHeaders,
    ) -> reqwest::RequestBuilder {
        builder
            .header("X-Device-Cert", &headers.device_cert_json)
            .header("X-Nonce", &headers.nonce)
            .header("X-Timestamp", headers.timestamp.to_string())
            .header("X-Signature", &headers.signature)
    }

    /// `POST /sync/push` (design doc "the exact wire contract").
    pub async fn push(
        &self,
        cert: &DeviceCert,
        signing_key: &SigningKey,
        meeting_id: &str,
        field: &str,
        logical_clock: i64,
        payload: &str,
    ) -> Result<SyncBlob, RelayError> {
        let headers = self.auth_headers(cert, signing_key).await?;
        let url = format!("{}/sync/push", self.base_url);
        let response = Self::apply_auth_headers(self.http.post(&url), &headers)
            .json(&PushRequest {
                meeting_id,
                field,
                logical_clock,
                payload,
            })
            .send()
            .await
            .map_err(|e| RelayError::Network(e.to_string()))?;

        Self::parse_response(response).await
    }

    /// `GET /sync/pull?since=<server_seq>` (design doc "the exact wire
    /// contract"). `since` is the server-assigned global sequence number
    /// watermark -- `0` for a fresh device, never a `logical_clock` value.
    pub async fn pull(
        &self,
        cert: &DeviceCert,
        signing_key: &SigningKey,
        since: i64,
    ) -> Result<Vec<SyncBlob>, RelayError> {
        let headers = self.auth_headers(cert, signing_key).await?;
        let url = format!("{}/sync/pull", self.base_url);
        let response = Self::apply_auth_headers(self.http.get(&url), &headers)
            .query(&[("since", since)])
            .send()
            .await
            .map_err(|e| RelayError::Network(e.to_string()))?;

        let wrapped: PullResponse = Self::parse_response(response).await?;
        Ok(wrapped.blobs)
    }

    /// Builds the four auth headers for a `GET /sync/ws` upgrade request.
    /// Exposed separately from `push`/`pull` since the WS client builds its
    /// own `http::Request` (via `tokio-tungstenite`) rather than using this
    /// client's `reqwest::Client`.
    pub async fn ws_auth_headers(&self, cert: &DeviceCert, signing_key: &SigningKey) -> Result<AuthHeaders, RelayError> {
        self.auth_headers(cert, signing_key).await
    }

    async fn parse_response<T: for<'de> Deserialize<'de>>(response: reqwest::Response) -> Result<T, RelayError> {
        let status = response.status();
        let body = response.text().await.map_err(|e| RelayError::Network(e.to_string()))?;

        if !status.is_success() {
            let message = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .or_else(|| v.get("error"))
                        .and_then(|s| s.as_str().map(str::to_string))
                })
                .unwrap_or(body);
            return Err(RelayError::Api {
                status: status.as_u16(),
                message,
            });
        }

        serde_json::from_str(&body).map_err(|e| RelayError::Decode(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Server;

    fn test_cert() -> DeviceCert {
        DeviceCert {
            device_id: "dev-1".to_string(),
            identity_id: "id-1".to_string(),
            public_key: "pk".to_string(),
            expires_at: "2099-01-01T00:00:00.000Z".to_string(),
            signature: "sig".to_string(),
        }
    }

    #[test]
    fn ws_url_swaps_https_for_wss() {
        std::env::set_var("VAERKSTED_SYNC_BASE_URL", "https://sync.example.com");
        assert_eq!(vaerksted_sync_ws_url(), "wss://sync.example.com/sync/ws");
        std::env::remove_var("VAERKSTED_SYNC_BASE_URL");
    }

    #[test]
    fn ws_incoming_message_parses_the_servers_actual_envelope_shape() {
        // Regression test: `maskin/apps/vaerksted-sync/src/lib/ws-registry.ts`'s
        // `fanOut()` sends `JSON.stringify({ type: 'sync_blob', blob: wireRow })`,
        // not a bare blob. An earlier version of this client parsed incoming WS
        // text directly as `SyncBlob`, which would have silently failed to
        // deserialize (logged and dropped) on every real live push.
        let raw = r#"{"type":"sync_blob","blob":{"id":"b1","device_id":"d1","identity_id":"i1","meeting_id":"m1","field":"title","logical_clock":3,"payload":"Hi","server_seq":9,"created_at":"2026-01-01T00:00:00Z"}}"#;
        let envelope: WsIncomingMessage = serde_json::from_str(raw).expect("must parse the real server envelope");
        assert_eq!(envelope.message_type, "sync_blob");
        assert_eq!(envelope.blob.server_seq, 9);
        assert_eq!(envelope.blob.meeting_id, "m1");
    }

    #[tokio::test]
    async fn push_sends_auth_headers_and_body_and_parses_blob() {
        let mut server = Server::new_async().await;
        let challenge_mock = server
            .mock("POST", "/auth/challenge")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"nonce":"n1","timestamp":1000}"#)
            .create_async()
            .await;
        let push_mock = server
            .mock("POST", "/sync/push")
            .match_header("x-nonce", "n1")
            .match_header("x-timestamp", "1000")
            .match_header("x-device-cert", mockito::Matcher::Any)
            .match_header("x-signature", mockito::Matcher::Any)
            .with_status(201)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{"id":"blob-1","device_id":"dev-1","identity_id":"id-1","meeting_id":"m1","field":"title","logical_clock":1,"payload":"Hello","server_seq":5,"created_at":"2026-01-01T00:00:00Z"}"#,
            )
            .create_async()
            .await;

        let client = SyncRelayClient::with_base_url(server.url());
        let signing_key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
        let cert = test_cert();

        let blob = client
            .push(&cert, &signing_key, "m1", "title", 1, "Hello")
            .await
            .unwrap();

        challenge_mock.assert_async().await;
        push_mock.assert_async().await;
        assert_eq!(blob.server_seq, 5);
        assert_eq!(blob.meeting_id, "m1");
    }

    #[tokio::test]
    async fn pull_sends_since_query_param() {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/auth/challenge")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"nonce":"n1","timestamp":1000}"#)
            .create_async()
            .await;
        let pull_mock = server
            .mock("GET", "/sync/pull")
            .match_query(mockito::Matcher::UrlEncoded("since".into(), "42".into()))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"blobs":[]}"#)
            .create_async()
            .await;

        let client = SyncRelayClient::with_base_url(server.url());
        let signing_key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
        let cert = test_cert();

        let blobs = client.pull(&cert, &signing_key, 42).await.unwrap();
        pull_mock.assert_async().await;
        assert!(blobs.is_empty());
    }

    #[tokio::test]
    async fn push_surfaces_api_error() {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/auth/challenge")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"nonce":"n1","timestamp":1000}"#)
            .create_async()
            .await;
        server
            .mock("POST", "/sync/push")
            .with_status(401)
            .with_header("content-type", "application/json")
            .with_body(r#"{"error":"unauthorized","message":"bad signature"}"#)
            .create_async()
            .await;

        let client = SyncRelayClient::with_base_url(server.url());
        let signing_key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
        let cert = test_cert();

        let err = client
            .push(&cert, &signing_key, "m1", "title", 1, "Hello")
            .await
            .expect_err("should fail");
        match err {
            RelayError::Api { status, message } => {
                assert_eq!(status, 401);
                assert!(message.contains("bad signature"));
            }
            other => panic!("expected Api error, got {other:?}"),
        }
    }
}
