//! Skjald Cloud accounts: install registration, entitlement and usage, per
//! `cloud/docs/contract-v2.md`. There is no sign-in: the first time Cloud is needed the app
//! registers itself (`POST /v1/installs`) and keeps the token it is given in the settings table,
//! next to the service URL (`cloud_run::URL_KEY` / `TOKEN_KEY`, unencrypted like the other keys).
//!
//! A *static key* (a beta tester's key stored with `api_set_cloud_connection`) works the same way
//! on the wire but is never replaced: only a token this module obtained (`cloud_token_kind` =
//! "install") is re-registered when the service answers 401.
//!
//! Nothing here blocks Settings: [`status`] never fails, it reports `stale` when the service
//! cannot be reached and shows what it last knew.

use async_trait::async_trait;
use reqwest::{Client, Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::time::Duration;
use tauri::State;

use crate::cloud_client::{fail, network, TokenRefresher};
use crate::cloud_processing::CloudError;
use crate::cloud_run::{TOKEN_KEY, URL_KEY};
use crate::retention::{get_setting, set_setting};
use crate::state::AppState;

/// "install" when this module registered the token, "static" for a key the person pasted.
pub const KIND_KEY: &str = "cloud_token_kind";
pub const INSTALL_ID_KEY: &str = "cloud_install_id";
/// The last `/v1/me` answer, shown (as stale) while the service cannot be reached.
pub const STATUS_CACHE_KEY: &str = "cloud_status_cache";

const KIND_INSTALL: &str = "install";
const KIND_STATIC: &str = "static";

/// The service a release talks to, fixed at build time with `SKJALD_CLOUD_URL=https://...`.
/// Empty in a build that did not set it: Cloud then needs the `cloud_url` setting.
pub const DEFAULT_SERVICE_URL: &str = match option_env!("SKJALD_CLOUD_URL") {
    Some(u) => u,
    None => "",
};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

fn http() -> Client {
    Client::builder().connect_timeout(Duration::from_secs(10)).build().expect("reqwest client")
}

/// The `cloud_url` override, else the build's default; `None` when neither is set.
pub async fn service_url(pool: &SqlitePool) -> Option<String> {
    let stored = get_setting(pool, URL_KEY).await.unwrap_or_default();
    let url = if stored.trim().is_empty() { DEFAULT_SERVICE_URL } else { stored.trim() };
    let url = url.trim_end_matches('/');
    (!url.is_empty()).then(|| url.to_string())
}

pub async fn stored_token(pool: &SqlitePool) -> Option<String> {
    get_setting(pool, TOKEN_KEY).await.map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

async fn token_kind(pool: &SqlitePool) -> Option<String> {
    get_setting(pool, KIND_KEY).await.filter(|k| !k.is_empty())
}

/// What the contract calls the platform. Only Apple platforms have Cloud.
pub fn platform_name() -> Option<&'static str> {
    if cfg!(target_os = "ios") {
        Some("ios")
    } else if cfg!(target_os = "macos") {
        Some("macos")
    } else {
        None
    }
}

// --- Registration ---------------------------------------------------------------------

/// `POST /v1/installs`: `(installId, token)`. The token is returned once.
pub async fn register_install(client: &Client, base: &str, platform: &str, app_version: &str) -> Result<(String, String), CloudError> {
    let res = client
        .post(format!("{base}/v1/installs"))
        .timeout(REQUEST_TIMEOUT)
        .json(&json!({ "platform": platform, "appVersion": app_version }))
        .send()
        .await
        .map_err(network)?;
    if !res.status().is_success() {
        return Err(fail(res).await);
    }
    let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
    let field = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    match (field("installId"), field("token")) {
        (Some(id), Some(token)) => Ok((id, token)),
        _ => Err(CloudError::Service("Unexpected answer: no token".into())),
    }
}

/// Registers this install and stores what it was given. Returns the new token.
async fn register_and_store(pool: &SqlitePool, client: &Client, base: &str) -> Result<String, CloudError> {
    let platform = platform_name().ok_or(CloudError::NotAvailable)?;
    let (install_id, token) = register_install(client, base, platform, env!("CARGO_PKG_VERSION")).await?;
    let stored = async {
        set_setting(pool, TOKEN_KEY, &token).await?;
        set_setting(pool, KIND_KEY, KIND_INSTALL).await?;
        set_setting(pool, INSTALL_ID_KEY, &install_id).await?;
        set_setting(pool, STATUS_CACHE_KEY, "").await
    }
    .await;
    stored.map_err(|e| CloudError::Service(format!("Could not save the cloud connection: {e}")))?;
    Ok(token)
}

/// Used by the job processor: on a 401 it asks for one new token, and only for a token this
/// module issued.
pub struct InstallRefresher {
    pub pool: SqlitePool,
}

#[async_trait]
impl TokenRefresher for InstallRefresher {
    async fn refresh(&self) -> Option<String> {
        if token_kind(&self.pool).await.as_deref() != Some(KIND_INSTALL) {
            return None;
        }
        let base = service_url(&self.pool).await?;
        log::warn!("cloud: the service refused this install's token, registering the install again");
        register_and_store(&self.pool, &http(), &base).await.map_err(|e| log::warn!("cloud: could not register again: {e}")).ok()
    }
}

// --- Authenticated calls --------------------------------------------------------------

#[derive(Clone, Copy)]
struct Opts {
    /// No token yet: register the install first.
    register_if_missing: bool,
    /// A 401 on an install token: register again and retry, once.
    reregister_on_401: bool,
}

async fn send(pool: &SqlitePool, method: Method, path: &str, body: Option<&Value>, opts: Opts) -> Result<Response, CloudError> {
    let base = service_url(pool).await.ok_or(CloudError::NotAvailable)?;
    let client = http();
    let mut token = match stored_token(pool).await {
        Some(t) => t,
        None if opts.register_if_missing => register_and_store(pool, &client, &base).await?,
        None => return Err(CloudError::NotSignedIn),
    };
    let mut registered_again = false;
    loop {
        let mut rb = client.request(method.clone(), format!("{base}{path}")).bearer_auth(&token).timeout(REQUEST_TIMEOUT);
        if let Some(b) = body {
            rb = rb.json(b);
        }
        let res = rb.send().await.map_err(network)?;
        if res.status() == StatusCode::UNAUTHORIZED
            && opts.reregister_on_401
            && !registered_again
            && token_kind(pool).await.as_deref() == Some(KIND_INSTALL)
        {
            log::warn!("cloud: the service answered 401 for the stored install token, registering the install again (once)");
            token = register_and_store(pool, &client, &base).await?;
            registered_again = true;
            continue;
        }
        return Ok(res);
    }
}

const NORMAL: Opts = Opts { register_if_missing: true, reregister_on_401: true };
const NO_REGISTER: Opts = Opts { register_if_missing: false, reregister_on_401: true };
const PLAIN: Opts = Opts { register_if_missing: false, reregister_on_401: false };

// --- Status ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    #[serde(default)]
    pub audio_seconds: f64,
    /// Absent for a key with no quota.
    #[serde(default)]
    pub limit_seconds: Option<f64>,
    #[serde(default)]
    pub period_start: Option<String>,
    #[serde(default)]
    pub period_end: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    /// There is a token for the service. Stays true while offline.
    pub connected: bool,
    /// The numbers are the last ones the service gave; it could not be reached now.
    pub stale: bool,
    /// "cloud" or "none"; absent until the service has answered once.
    pub plan: Option<String>,
    pub usage: Option<Usage>,
    pub trial_seconds_left: Option<f64>,
    pub install_id: Option<String>,
    /// A plain sentence for the row when something is wrong.
    pub error: Option<String>,
    /// Where this install talks to: the override, else the build's default. For the developer
    /// panel; nothing else shows it.
    #[serde(default)]
    pub service_url: Option<String>,
    /// "install", or "static" for a beta key someone pasted.
    #[serde(default)]
    pub token_kind: Option<String>,
}

impl CloudStatus {
    fn disconnected(error: Option<String>) -> Self {
        Self { connected: false, stale: false, plan: None, usage: None, trial_seconds_left: None, install_id: None, error, service_url: None, token_kind: None }
    }

    /// A beta key: the service has no install record for it (so `/v1/me` answers 403), it is
    /// not subject to the plan or the quota, and the app treats it as being on the cloud plan.
    fn beta_key() -> Self {
        Self { connected: true, stale: false, plan: Some("cloud".to_string()), usage: None, trial_seconds_left: None, install_id: None, error: None, service_url: None, token_kind: None }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Me {
    #[serde(default)]
    install_id: Option<String>,
    plan: String,
    #[serde(default)]
    usage: Option<Usage>,
    #[serde(default)]
    trial: Option<Trial>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Trial {
    seconds_left: f64,
}

fn status_from(me: Me) -> CloudStatus {
    CloudStatus {
        connected: true,
        stale: false,
        plan: Some(me.plan),
        usage: me.usage,
        trial_seconds_left: me.trial.map(|t| t.seconds_left),
        install_id: me.install_id,
        error: None,
        service_url: None,
        token_kind: None,
    }
}

async fn stale_status(pool: &SqlitePool, error: Option<String>) -> CloudStatus {
    let cached = get_setting(pool, STATUS_CACHE_KEY).await.and_then(|s| serde_json::from_str::<CloudStatus>(&s).ok());
    let mut s = cached.unwrap_or_else(|| CloudStatus::disconnected(None));
    s.connected = true;
    s.stale = true;
    s.error = error;
    s
}

/// `GET /v1/me`, never an error: a service that cannot be reached is `connected` and `stale`.
/// With no token at all (and nothing to register), `connected` is false.
pub async fn status(pool: &SqlitePool, opts_register: bool) -> CloudStatus {
    let mut s = status_inner(pool, opts_register).await;
    s.service_url = service_url(pool).await;
    s.token_kind = token_kind(pool).await;
    s
}

async fn status_inner(pool: &SqlitePool, opts_register: bool) -> CloudStatus {
    if stored_token(pool).await.is_none() && !opts_register {
        return CloudStatus::disconnected(None);
    }
    let opts = if opts_register { NORMAL } else { NO_REGISTER };
    let is_beta_key = token_kind(pool).await.as_deref() == Some(KIND_STATIC);
    match send(pool, Method::GET, "/v1/me", None, opts).await {
        // The real service answers a beta key on /v1/me with 403 (no install record to describe).
        // The key itself is fine: an unknown or revoked one is a 401, handled below.
        Ok(res) if is_beta_key && res.status() == StatusCode::FORBIDDEN => CloudStatus::beta_key(),
        Ok(res) if res.status().is_success() => match res.json::<Me>().await {
            Ok(me) => {
                let s = status_from(me);
                if let Ok(json) = serde_json::to_string(&s) {
                    let _ = set_setting(pool, STATUS_CACHE_KEY, &json).await;
                }
                s
            }
            Err(e) => stale_status(pool, Some(format!("Unexpected answer: {e}"))).await,
        },
        Ok(res) => match fail(res).await {
            CloudError::NotSignedIn => CloudStatus::disconnected(Some(CloudError::NotSignedIn.to_string())),
            e => stale_status(pool, Some(e.to_string())).await,
        },
        Err(CloudError::NotSignedIn) | Err(CloudError::NotAvailable) if stored_token(pool).await.is_none() => CloudStatus::disconnected(None),
        Err(CloudError::NotSignedIn) => CloudStatus::disconnected(Some(CloudError::NotSignedIn.to_string())),
        Err(e) => stale_status(pool, Some(e.to_string())).await,
    }
}

// --- Entitlement ----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntitlementResult {
    pub plan: String,
    pub expires_at: Option<String>,
}

/// `PUT /v1/entitlements/apple` with the StoreKit 2 JWS.
pub async fn register_entitlement(pool: &SqlitePool, signed_transaction: &str) -> Result<EntitlementResult, CloudError> {
    let res = send(pool, Method::PUT, "/v1/entitlements/apple", Some(&json!({ "signedTransaction": signed_transaction })), NORMAL).await?;
    match res.status() {
        s if s.is_success() => {
            let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
            // The plan changed: what was cached no longer says so.
            let _ = set_setting(pool, STATUS_CACHE_KEY, "").await;
            Ok(EntitlementResult {
                plan: v.get("plan").and_then(Value::as_str).unwrap_or("none").to_string(),
                expires_at: v.get("expiresAt").and_then(Value::as_str).map(str::to_string),
            })
        }
        StatusCode::UNPROCESSABLE_ENTITY => Err(CloudError::Service("This purchase could not be verified.".into())),
        StatusCode::CONFLICT => Err(CloudError::Service("This subscription is already in use on another install.".into())),
        _ => Err(fail(res).await),
    }
}

// --- Disconnect -----------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisconnectResult {
    /// The service confirmed it deleted this install's record.
    pub service_deleted: bool,
    /// Set when `service_deleted` is false: why, in a sentence.
    pub message: Option<String>,
}

/// Forgets the connection on this device (always). Also asks the service to delete the install
/// record (`DELETE /v1/installs/me`); if that cannot be done the local copy is cleared anyway and
/// the result says the service's copy remains.
pub async fn disconnect(pool: &SqlitePool) -> DisconnectResult {
    let result = if stored_token(pool).await.is_none() {
        DisconnectResult { service_deleted: false, message: Some("There was no connection to delete.".into()) }
    } else if token_kind(pool).await.as_deref() != Some(KIND_INSTALL) {
        DisconnectResult { service_deleted: false, message: Some("A shared key has no install record on the service.".into()) }
    } else {
        match send(pool, Method::DELETE, "/v1/installs/me", None, PLAIN).await {
            // Gone, or the service had already forgotten it (401/404): either way nothing remains.
            Ok(res) if res.status().is_success() || matches!(res.status(), StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED) => {
                DisconnectResult { service_deleted: true, message: None }
            }
            Ok(res) => {
                let e = fail(res).await;
                DisconnectResult { service_deleted: false, message: Some(format!("The service did not delete this install's record ({e}). It was forgotten on this device.")) }
            }
            Err(e) => DisconnectResult {
                service_deleted: false,
                message: Some(format!("{e} The service's copy of this install was not deleted; it was forgotten on this device.")),
            },
        }
    };
    let _ = clear_local(pool).await;
    result
}

/// Clears everything this device holds about the connection.
pub async fn clear_local(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    for key in [URL_KEY, TOKEN_KEY, KIND_KEY, INSTALL_ID_KEY, STATUS_CACHE_KEY] {
        set_setting(pool, key, "").await?;
    }
    Ok(())
}

/// A token the person supplied (a beta key): never replaced by registration.
pub async fn store_static_key(pool: &SqlitePool, url: &str, token: &str) -> Result<(), sqlx::Error> {
    set_setting(pool, URL_KEY, url).await?;
    set_setting(pool, TOKEN_KEY, token).await?;
    set_setting(pool, KIND_KEY, KIND_STATIC).await?;
    set_setting(pool, INSTALL_ID_KEY, "").await?;
    set_setting(pool, STATUS_CACHE_KEY, "").await
}

/// A service address the app may send audio and a token to: https, or http only to this
/// machine (a service run for development). The host is parsed, not prefix-matched:
/// `http://localhost.example.com` is not this machine.
pub fn validate_service_url(raw: &str) -> Result<String, String> {
    const MESSAGE: &str = "The service address must start with https:// (http:// is only allowed for localhost).";
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| MESSAGE.to_string())?;
    let local = matches!(url.host_str(), Some("localhost") | Some("127.0.0.1") | Some("[::1]"));
    match url.scheme() {
        "https" if url.host_str().is_some() => {}
        "http" if local => {}
        _ => return Err(MESSAGE.to_string()),
    }
    Ok(url.as_str().trim_end_matches('/').to_string())
}

/// Points the app at a service (an empty address goes back to the build's default). A token
/// belongs to the service that issued it, so changing the address forgets it: it must never be
/// sent somewhere else.
pub async fn set_service_url(pool: &SqlitePool, raw: &str) -> Result<(), String> {
    let new = if raw.trim().is_empty() { String::new() } else { validate_service_url(raw)? };
    let before = service_url(pool).await.unwrap_or_default();
    set_setting(pool, URL_KEY, &new).await.map_err(|e| e.to_string())?;
    let after = service_url(pool).await.unwrap_or_default();
    if before != after {
        for key in [TOKEN_KEY, KIND_KEY, INSTALL_ID_KEY, STATUS_CACHE_KEY] {
            set_setting(pool, key, "").await.map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// --- Commands -------------------------------------------------------------------------

/// Registers this install if it has no token yet and returns the status. An error only when
/// registration itself failed (no service to reach, rate limited).
#[tauri::command]
pub async fn api_cloud_connect(state: State<'_, AppState>) -> Result<CloudStatus, String> {
    let pool = state.db_manager.pool();
    let base = service_url(pool).await.ok_or_else(|| CloudError::NotAvailable.to_string())?;
    if stored_token(pool).await.is_none() {
        register_and_store(pool, &http(), &base).await.map_err(|e| e.to_string())?;
    }
    Ok(status(pool, true).await)
}

/// Developer panel: where the app talks to. See `set_service_url`.
#[tauri::command]
pub async fn api_set_cloud_service_url(state: State<'_, AppState>, url: String) -> Result<CloudStatus, String> {
    let pool = state.db_manager.pool();
    set_service_url(pool, &url).await?;
    Ok(status(pool, false).await)
}

#[tauri::command]
pub async fn api_cloud_status(state: State<'_, AppState>) -> Result<CloudStatus, String> {
    Ok(status(state.db_manager.pool(), false).await)
}

#[tauri::command]
pub async fn api_cloud_register_entitlement(state: State<'_, AppState>, signed_transaction: String) -> Result<EntitlementResult, String> {
    if signed_transaction.trim().is_empty() {
        return Err("There is no purchase to register.".to_string());
    }
    register_entitlement(state.db_manager.pool(), signed_transaction.trim()).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn api_cloud_disconnect(state: State<'_, AppState>) -> Result<DisconnectResult, String> {
    Ok(disconnect(state.db_manager.pool()).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use axum::{
        extract::State as AxState,
        http::{HeaderMap, StatusCode as Code},
        routing::{delete, get, post, put},
        Json, Router,
    };
    use std::collections::HashSet;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Svc {
        registrations: usize,
        valid: HashSet<String>,
        deleted: bool,
        entitlement: u16,
    }
    type Shared = Arc<Mutex<Svc>>;

    fn bearer(h: &HeaderMap) -> String {
        h.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").trim_start_matches("Bearer ").to_string()
    }

    async fn serve() -> (String, Shared) {
        let svc: Shared = Arc::new(Mutex::new(Svc { entitlement: 200, ..Default::default() }));
        svc.lock().unwrap().valid.insert("beta-key".into());
        let app = Router::new()
            .route(
                "/v1/installs",
                post(|AxState(s): AxState<Shared>, Json(body): Json<serde_json::Value>| async move {
                    assert!(body["platform"].is_string() && body["appVersion"].is_string());
                    let mut g = s.lock().unwrap();
                    g.registrations += 1;
                    let token = format!("inst-{}", g.registrations);
                    g.valid.insert(token.clone());
                    (Code::CREATED, Json(json!({"installId": format!("id-{}", g.registrations), "token": token})))
                }),
            )
            .route(
                "/v1/me",
                get(|AxState(s): AxState<Shared>, h: HeaderMap| async move {
                    if !s.lock().unwrap().valid.contains(&bearer(&h)) {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    // The real service has no install record to describe for a shared key.
                    if bearer(&h) == "beta-key" {
                        return (Code::FORBIDDEN, Json(json!({"error":"A shared key has no install record on the service."})));
                    }
                    (
                        Code::OK,
                        Json(json!({"installId":"id-1","plan":"none",
                            "usage":{"audioSeconds":120.5,"limitSeconds":1800,"periodStart":"2026-10-01T00:00:00Z","periodEnd":"2026-11-01T00:00:00Z"},
                            "trial":{"secondsLeft":1679.5}})),
                    )
                }),
            )
            .route(
                "/v1/entitlements/apple",
                put(|AxState(s): AxState<Shared>, h: HeaderMap, Json(b): Json<serde_json::Value>| async move {
                    let g = s.lock().unwrap();
                    if !g.valid.contains(&bearer(&h)) {
                        return (Code::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    assert_eq!(b["signedTransaction"], "jws");
                    match g.entitlement {
                        200 => (Code::OK, Json(json!({"plan":"cloud","expiresAt":"2026-11-01T00:00:00Z"}))),
                        c => (Code::from_u16(c).unwrap(), Json(json!({"error":"no"}))),
                    }
                }),
            )
            .route(
                "/v1/installs/me",
                delete(|AxState(s): AxState<Shared>| async move {
                    s.lock().unwrap().deleted = true;
                    Code::NO_CONTENT
                }),
            )
            .with_state(svc.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), svc)
    }

    async fn pool_for(url: &str) -> SqlitePool {
        let pool = test_pool().await;
        set_setting(&pool, URL_KEY, url).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn cloud_connect_registers_once_and_reuses_the_token() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        assert!(!status(&pool, false).await.connected, "nothing registered yet, and status never registers");
        assert_eq!(svc.lock().unwrap().registrations, 0);
        let s = status(&pool, true).await;
        assert!(s.connected && !s.stale);
        assert_eq!(s.plan.as_deref(), Some("none"));
        assert_eq!(s.trial_seconds_left, Some(1679.5));
        let u = s.usage.clone().unwrap();
        assert_eq!((u.audio_seconds, u.limit_seconds), (120.5, Some(1800.0)));
        let again = status(&pool, true).await;
        assert!(again.connected);
        assert_eq!(svc.lock().unwrap().registrations, 1, "idempotent: the stored token is reused");
        assert_eq!(stored_token(&pool).await.as_deref(), Some("inst-1"));
        assert_eq!(token_kind(&pool).await.as_deref(), Some(KIND_INSTALL));
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["usage"]["audioSeconds"], 120.5);
        assert_eq!(v["trialSecondsLeft"], 1679.5);
    }

    #[tokio::test]
    async fn cloud_a_refused_install_token_registers_again_once() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        status(&pool, true).await;
        svc.lock().unwrap().valid.clear(); // the service forgot this install
        let s = status(&pool, false).await;
        assert!(s.connected && !s.stale, "{s:?}");
        assert_eq!(svc.lock().unwrap().registrations, 2);
        assert_eq!(stored_token(&pool).await.as_deref(), Some("inst-2"));
        // If the new token is refused too, it does not loop: one re-registration per call.
        let (url2, svc2) = serve().await;
        let pool2 = pool_for(&url2).await;
        status(&pool2, true).await;
        svc2.lock().unwrap().valid.clear();
        let refresher = InstallRefresher { pool: pool2.clone() };
        assert_eq!(refresher.refresh().await.as_deref(), Some("inst-2"));
    }

    #[tokio::test]
    async fn cloud_a_static_key_is_never_replaced() {
        let (url, svc) = serve().await;
        let pool = test_pool().await;
        store_static_key(&pool, &url, "beta-key").await.unwrap();
        assert!(status(&pool, false).await.connected);
        svc.lock().unwrap().valid.clear();
        let s = status(&pool, false).await;
        assert!(!s.connected && s.error.is_some());
        assert_eq!(svc.lock().unwrap().registrations, 0);
        assert_eq!(stored_token(&pool).await.as_deref(), Some("beta-key"));
        assert!(InstallRefresher { pool: pool.clone() }.refresh().await.is_none());
    }

    #[tokio::test]
    async fn cloud_status_offline_is_connected_and_stale_never_an_error() {
        let (url, _svc) = serve().await;
        let pool = pool_for(&url).await;
        status(&pool, true).await;
        // The service goes away: same token, a port nothing listens on.
        set_setting(&pool, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        let s = status(&pool, false).await;
        assert!(s.connected && s.stale);
        assert_eq!(s.plan.as_deref(), Some("none"), "shows what it last knew");
        assert_eq!(s.usage.unwrap().audio_seconds, 120.5);
        assert!(s.error.is_some());
        // Never reached at all: still connected, with nothing to show.
        let fresh = test_pool().await;
        set_setting(&fresh, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        set_setting(&fresh, TOKEN_KEY, "t").await.unwrap();
        let s = status(&fresh, false).await;
        assert!(s.connected && s.stale && s.plan.is_none());
    }

    #[tokio::test]
    async fn cloud_entitlement_registers_and_maps_refusals() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        let r = register_entitlement(&pool, "jws").await.unwrap();
        assert_eq!((r.plan.as_str(), r.expires_at.as_deref()), ("cloud", Some("2026-11-01T00:00:00Z")));
        assert_eq!(svc.lock().unwrap().registrations, 1, "registers the install on first use");
        svc.lock().unwrap().entitlement = 422;
        assert!(matches!(register_entitlement(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("could not be verified")));
        svc.lock().unwrap().entitlement = 409;
        assert!(matches!(register_entitlement(&pool, "jws").await, Err(CloudError::Service(m)) if m.contains("another install")));
    }

    #[tokio::test]
    async fn cloud_disconnect_deletes_the_service_copy_and_clears_the_device() {
        let (url, svc) = serve().await;
        let pool = pool_for(&url).await;
        status(&pool, true).await;
        let r = disconnect(&pool).await;
        assert!(r.service_deleted && r.message.is_none());
        assert!(svc.lock().unwrap().deleted);
        assert!(stored_token(&pool).await.is_none());
        assert!(!status(&pool, false).await.connected);
    }

    #[tokio::test]
    async fn cloud_disconnect_offline_clears_locally_and_says_the_service_copy_remains() {
        let pool = test_pool().await;
        set_setting(&pool, URL_KEY, "http://127.0.0.1:1").await.unwrap();
        set_setting(&pool, TOKEN_KEY, "t").await.unwrap();
        set_setting(&pool, KIND_KEY, KIND_INSTALL).await.unwrap();
        let r = disconnect(&pool).await;
        assert!(!r.service_deleted);
        assert!(r.message.unwrap().contains("not deleted"));
        assert!(stored_token(&pool).await.is_none());
        assert_eq!(get_setting(&pool, URL_KEY).await.unwrap_or_default(), "");
    }

    /// Against a running `cloud/` service (no Apple or OpenRouter needed):
    /// `CLOUD_TEST_URL=http://localhost:8799 cargo test -p skjald --lib live_account -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_account_round_trip() {
        let url = std::env::var("CLOUD_TEST_URL").expect("CLOUD_TEST_URL");
        let pool = pool_for(&url).await;
        let s = status(&pool, true).await;
        println!("status after connect: {s:?}");
        assert!(s.connected && !s.stale && s.plan.is_some());
        // Apple verification is not configured on a dev service (503) or the string is refused (400/422).
        let refused = register_entitlement(&pool, "aaa.bbb.ccc").await;
        println!("entitlement with a bogus JWS: {refused:?}");
        assert!(matches!(refused, Err(CloudError::Service(_))));
        let r = disconnect(&pool).await;
        println!("disconnect: {r:?}");
        assert!(r.service_deleted);
        assert!(!status(&pool, false).await.connected);
    }

    #[tokio::test]
    async fn a_beta_key_the_service_answers_with_403_is_connected_and_on_the_cloud_plan() {
        let (url, _svc) = serve().await;
        let pool = test_pool().await;
        store_static_key(&pool, &url, "beta-key").await.unwrap();
        let s = status(&pool, false).await;
        assert!(s.connected && !s.stale && s.error.is_none());
        assert_eq!(s.plan.as_deref(), Some("cloud"), "no quota applies to a beta key, so the UI must not ask for a plan");
        assert!(s.usage.is_none() && s.trial_seconds_left.is_none());
        assert_eq!(s.token_kind.as_deref(), Some("static"));
        assert_eq!(s.service_url.as_deref(), Some(url.as_str()));
    }

    #[tokio::test]
    async fn an_install_token_status_names_its_service_and_kind() {
        let (url, _svc) = serve().await;
        let pool = pool_for(&url).await;
        let s = status(&pool, true).await;
        assert_eq!((s.token_kind.as_deref(), s.service_url.as_deref()), (Some("install"), Some(url.as_str())));
    }

    #[test]
    fn only_https_or_this_machine_is_a_service_address() {
        assert_eq!(validate_service_url(" https://cloud.example.com/ ").unwrap(), "https://cloud.example.com");
        assert_eq!(validate_service_url("http://localhost:8787").unwrap(), "http://localhost:8787");
        assert_eq!(validate_service_url("http://127.0.0.1:8787/").unwrap(), "http://127.0.0.1:8787");
        for bad in ["http://cloud.example.com", "http://localhost.example.com", "http://127.0.0.1.evil.io", "ftp://x", "cloud.example.com", "", "https://"] {
            assert!(validate_service_url(bad).is_err(), "{bad} must be refused");
        }
    }

    #[tokio::test]
    async fn changing_the_service_forgets_the_token_but_the_same_service_keeps_it() {
        let (url, _svc) = serve().await;
        let pool = pool_for(&url).await;
        status(&pool, true).await;
        assert!(stored_token(&pool).await.is_some());
        set_service_url(&pool, &url).await.unwrap();
        assert!(stored_token(&pool).await.is_some(), "same address: nothing to forget");
        set_service_url(&pool, "https://other.example.com").await.unwrap();
        assert!(stored_token(&pool).await.is_none(), "a token must never be sent to a different service");
        assert_eq!(token_kind(&pool).await, None);
        assert_eq!(service_url(&pool).await.as_deref(), Some("https://other.example.com"));
        assert!(set_service_url(&pool, "http://evil.example.com").await.is_err());
        assert_eq!(service_url(&pool).await.as_deref(), Some("https://other.example.com"), "a refused address changes nothing");
    }

    /// Against a real `cloud/` service (see docs/CLOUD_INTERNAL_TESTING.md): a beta key is one of its
    /// `API_KEYS`, and the service answers it with 403 on `/v1/me`, which the app must read as
    /// "connected, on the cloud plan", while a wrong key is "not connected".
    /// `CLOUD_TEST_URL=http://localhost:8787 CLOUD_TEST_TOKEN=<beta key> cargo test -p skjald --lib live_beta -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_beta_key_status() {
        let (url, token) = (std::env::var("CLOUD_TEST_URL").expect("CLOUD_TEST_URL"), std::env::var("CLOUD_TEST_TOKEN").expect("CLOUD_TEST_TOKEN"));
        let pool = test_pool().await;
        store_static_key(&pool, &url, &token).await.unwrap();
        let s = status(&pool, false).await;
        assert!(s.connected && !s.stale, "{s:?}");
        assert_eq!(s.plan.as_deref(), Some("cloud"));
        store_static_key(&pool, &url, "not-a-key").await.unwrap();
        let s = status(&pool, false).await;
        assert!(!s.connected && s.error.is_some(), "{s:?}");
    }
}
