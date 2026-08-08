//! HTTP client for vaerksted-auth's public API (design doc §6 steps 2-3;
//! `maskin/apps/vaerksted-auth/src/routes/{identities,devices}.ts` for the
//! exact contract this mirrors).
//!
//! Follows the general shape of `api::api::make_api_request` (a plain
//! `reqwest` call, JSON body/response, `Result<T, String>`-style errors) but
//! is a fresh, purpose-built client rather than a reuse of that function --
//! `make_api_request` is wired to the legacy `/get-profile` local API server
//! and its auth-token/header plumbing doesn't fit this callers's needs.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

/// vaerksted-auth's base URL. **Hardcoded placeholder, following the same
/// pattern as `api::api::APP_SERVER_URL`** -- this needs to become real
/// config (an app setting, a build-time env var baked into the bundle, or
/// similar) before this ships, since a Tauri app has no `.env` file to read
/// at runtime the way a server does. Overridable via the `VAERKSTED_AUTH_BASE_URL`
/// process environment variable so tests (and anyone running a local
/// vaerksted-auth instance during development) don't need to touch this
/// constant.
pub const DEFAULT_VAERKSTED_AUTH_BASE_URL: &str = "https://auth.vaerksted.ai";

pub fn vaerksted_auth_base_url() -> String {
    std::env::var("VAERKSTED_AUTH_BASE_URL").unwrap_or_else(|_| DEFAULT_VAERKSTED_AUTH_BASE_URL.to_string())
}

#[derive(Debug)]
pub enum SyncClientError {
    /// Transport-level failure (DNS, connection refused, timeout, TLS, ...) --
    /// no HTTP response was received at all.
    Network(String),
    /// A non-2xx HTTP response, with the status code and whatever body/error
    /// message the server returned (vaerksted-auth's routes always return
    /// `{"error": "...", "message"?: "..."}` on failure -- see e.g.
    /// `routes/identities.ts`).
    Api { status: u16, message: String },
    /// The response body didn't deserialize into the expected shape.
    Decode(String),
}

impl fmt::Display for SyncClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SyncClientError::Network(msg) => write!(f, "network error: {}", msg),
            SyncClientError::Api { status, message } => {
                write!(f, "vaerksted-auth returned {}: {}", status, message)
            }
            SyncClientError::Decode(msg) => write!(f, "failed to decode response: {}", msg),
        }
    }
}

impl std::error::Error for SyncClientError {}

impl From<SyncClientError> for String {
    fn from(err: SyncClientError) -> Self {
        err.to_string()
    }
}

#[derive(Debug, Serialize)]
struct IdentitiesRequest<'a> {
    supabase_access_token: &'a str,
}

/// `POST /identities` response (`maskin/apps/vaerksted-auth/src/routes/identities.ts`).
/// Idempotent/upsert -- 200 for an existing identity, 201 for a new one; the
/// response shape is identical either way, so this client doesn't need to
/// distinguish them.
#[derive(Debug, Clone, Deserialize)]
pub struct IdentitiesResponse {
    pub identity_id: String,
    pub email: Option<String>,
    pub session_token: String,
}

#[derive(Debug, Serialize)]
struct RegisterDeviceRequest<'a> {
    public_key: &'a str,
    platform: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<&'a str>,
}

/// `POST /devices` response (`maskin/apps/vaerksted-auth/src/routes/devices.ts`).
/// This **is** the device cert (design doc §5's `device_cert` shape) --
/// stored verbatim by the caller, see `database::repositories::device_cert`.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCertResponse {
    pub device_id: String,
    pub identity_id: String,
    pub public_key: String,
    pub expires_at: String,
    pub signature: String,
}

#[derive(Debug, Serialize)]
struct SupabaseRefreshRequest<'a> {
    refresh_token: &'a str,
}

/// Response from Supabase Auth's own REST token-refresh endpoint (`POST
/// {SUPABASE_URL}/auth/v1/token?grant_type=refresh_token`) -- **not**
/// vaerksted-auth's API. Documented at supabase.com/docs but not verified
/// against a live project in this environment (no real Supabase credentials
/// exist here) -- see `refresh_supabase_session` below.
#[derive(Debug, Clone, Deserialize)]
pub struct SupabaseSession {
    pub access_token: String,
    pub refresh_token: String,
}

pub struct SyncClient {
    http: reqwest::Client,
    base_url: String,
}

impl Default for SyncClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncClient {
    pub fn new() -> Self {
        Self::with_base_url(vaerksted_auth_base_url())
    }

    /// Exposed for tests, which point this at a local `mockito` server
    /// instead of the real (placeholder) vaerksted-auth URL.
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(15))
                .build()
                .expect("Failed to build vaerksted-auth HTTP client"),
            base_url: base_url.into(),
        }
    }

    /// Design doc §6 step 2: exchange a Supabase access token for a
    /// vaerksted-auth identity + session token. `POST /identities` is
    /// idempotent (upsert keyed by `supabase_user_id`), so this is the only
    /// call needed regardless of whether the identity already exists --
    /// there's no separate "login to an existing identity" call required
    /// here (that's `POST /sessions`, for flows that don't go through
    /// `enable_sync`).
    pub async fn create_or_login_identity(
        &self,
        supabase_access_token: &str,
    ) -> Result<IdentitiesResponse, SyncClientError> {
        let url = format!("{}/identities", self.base_url);
        let response = self
            .http
            .post(&url)
            .json(&IdentitiesRequest {
                supabase_access_token,
            })
            .send()
            .await
            .map_err(|e| SyncClientError::Network(e.to_string()))?;

        Self::parse_response(response).await
    }

    /// Design doc §6 step 3: register this device's public key against the
    /// session from step 2 and receive back the signed device cert.
    pub async fn register_device(
        &self,
        session_token: &str,
        public_key: &str,
        platform: &str,
        display_name: Option<&str>,
    ) -> Result<DeviceCertResponse, SyncClientError> {
        let url = format!("{}/devices", self.base_url);
        let response = self
            .http
            .post(&url)
            .bearer_auth(session_token)
            .json(&RegisterDeviceRequest {
                public_key,
                platform,
                display_name,
            })
            .send()
            .await
            .map_err(|e| SyncClientError::Network(e.to_string()))?;

        Self::parse_response(response).await
    }

    async fn parse_response<T: for<'de> Deserialize<'de>>(
        response: reqwest::Response,
    ) -> Result<T, SyncClientError> {
        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|e| SyncClientError::Network(e.to_string()))?;

        if !status.is_success() {
            // vaerksted-auth's error shape is `{"error": "...", "message"?: "..."}`
            // (see e.g. routes/identities.ts) -- fall back to the raw body if it
            // doesn't parse, so nothing about a malformed error response is lost.
            let message = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .or_else(|| v.get("error"))
                        .and_then(|s| s.as_str().map(str::to_string))
                })
                .unwrap_or(body);
            return Err(SyncClientError::Api {
                status: status.as_u16(),
                message,
            });
        }

        serde_json::from_str(&body).map_err(|e| SyncClientError::Decode(e.to_string()))
    }
}

/// Supabase Auth's own REST refresh-token exchange -- **not** vaerksted-auth,
/// and not the Supabase JS SDK (this runs in Rust, off the background
/// renewal worker, with no webview available). Per Supabase's documented
/// (but here-unverified) Auth REST API:
/// `POST {supabase_url}/auth/v1/token?grant_type=refresh_token` with header
/// `apikey: <anon key>` and JSON body `{"refresh_token": "..."}`, returning a
/// fresh `{access_token, refresh_token, ...}` pair. **Assumption, not tested
/// against a live Supabase project in this environment** -- verify the exact
/// shape (and whether `apikey` alone is sufficient, or an `Authorization:
/// Bearer <anon key>` header is also required) once the dedicated vaerksted
/// Supabase project exists.
pub async fn refresh_supabase_session(
    supabase_url: &str,
    supabase_anon_key: &str,
    refresh_token: &str,
) -> Result<SupabaseSession, SyncClientError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .expect("Failed to build Supabase refresh HTTP client");

    let url = format!("{}/auth/v1/token?grant_type=refresh_token", supabase_url.trim_end_matches('/'));
    let response = client
        .post(&url)
        .header("apikey", supabase_anon_key)
        .json(&SupabaseRefreshRequest { refresh_token })
        .send()
        .await
        .map_err(|e| SyncClientError::Network(e.to_string()))?;

    SyncClient::parse_response(response).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Server;

    #[tokio::test]
    async fn create_or_login_identity_parses_success_response() {
        let mut server = Server::new_async().await;
        let mock = server
            .mock("POST", "/identities")
            .match_header("content-type", "application/json")
            .with_status(201)
            .with_header("content-type", "application/json")
            .with_body(r#"{"identity_id":"id-1","email":"a@b.com","session_token":"tok-1"}"#)
            .create_async()
            .await;

        let client = SyncClient::with_base_url(server.url());
        let result = client.create_or_login_identity("supabase-token").await.unwrap();

        mock.assert_async().await;
        assert_eq!(result.identity_id, "id-1");
        assert_eq!(result.email.as_deref(), Some("a@b.com"));
        assert_eq!(result.session_token, "tok-1");
    }

    #[tokio::test]
    async fn create_or_login_identity_surfaces_api_error() {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/identities")
            .with_status(401)
            .with_header("content-type", "application/json")
            .with_body(r#"{"error":"unauthorized","message":"Supabase access token is invalid or expired"}"#)
            .create_async()
            .await;

        let client = SyncClient::with_base_url(server.url());
        let err = client
            .create_or_login_identity("bad-token")
            .await
            .expect_err("should fail");

        match err {
            SyncClientError::Api { status, message } => {
                assert_eq!(status, 401);
                assert!(message.contains("invalid or expired"));
            }
            other => panic!("expected Api error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn register_device_sends_bearer_token_and_parses_cert() {
        let mut server = Server::new_async().await;
        let mock = server
            .mock("POST", "/devices")
            .match_header("authorization", "Bearer session-tok")
            .with_status(201)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{"device_id":"dev-1","identity_id":"id-1","public_key":"pk","expires_at":"2026-08-09T00:00:00.000Z","signature":"sig"}"#,
            )
            .create_async()
            .await;

        let client = SyncClient::with_base_url(server.url());
        let cert = client
            .register_device("session-tok", "pk", "macos", Some("Test Mac"))
            .await
            .unwrap();

        mock.assert_async().await;
        assert_eq!(cert.device_id, "dev-1");
        assert_eq!(cert.identity_id, "id-1");
        assert_eq!(cert.expires_at, "2026-08-09T00:00:00.000Z");
    }

    #[tokio::test]
    async fn register_device_surfaces_conflict_on_duplicate_public_key() {
        let mut server = Server::new_async().await;
        server
            .mock("POST", "/devices")
            .with_status(409)
            .with_header("content-type", "application/json")
            .with_body(r#"{"error":"conflict","message":"This device public key is already registered"}"#)
            .create_async()
            .await;

        let client = SyncClient::with_base_url(server.url());
        let err = client
            .register_device("session-tok", "pk", "macos", None)
            .await
            .expect_err("should fail");

        match err {
            SyncClientError::Api { status, .. } => assert_eq!(status, 409),
            other => panic!("expected Api error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn refresh_supabase_session_sends_apikey_header() {
        let mut server = Server::new_async().await;
        let mock = server
            .mock("POST", "/auth/v1/token")
            .match_query(mockito::Matcher::UrlEncoded("grant_type".into(), "refresh_token".into()))
            .match_header("apikey", "anon-key")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(r#"{"access_token":"new-access","refresh_token":"new-refresh"}"#)
            .create_async()
            .await;

        let session = refresh_supabase_session(&server.url(), "anon-key", "old-refresh")
            .await
            .unwrap();

        mock.assert_async().await;
        assert_eq!(session.access_token, "new-access");
        assert_eq!(session.refresh_token, "new-refresh");
    }
}
