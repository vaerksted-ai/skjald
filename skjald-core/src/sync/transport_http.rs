//! The real [`Transport`]: the existing Skjald Cloud session (service address and bearer token from the
//! settings table, `cloud::account`) over `/v1/sync/*` and `/v1/devices` (contract v4).
//!
//! Every sync request carries `X-Skjald-Client` (through the shared client builder) and, once the
//! device is registered, `X-Skjald-Device`. A 401 on a session token signs the device out here exactly
//! as every other Cloud call does; the engine then reports `SignInRequired` and keeps all local data.

use super::transport::*;
use crate::cloud::account::{clear_session, service_url, stored_token, token_kind, KIND_SESSION};
use crate::cloud::client::client_builder;
use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use std::time::Duration;

pub struct HttpTransport {
    pool: SqlitePool,
}

impl HttpTransport {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    async fn call(&self, method: Method, path: &str, device: Option<&str>, body: Option<&Value>) -> Result<(StatusCode, Value, Option<u64>), TransportError> {
        let base = service_url(&self.pool).await.ok_or_else(|| TransportError::Network("Skjald Cloud is not set up on this device.".into()))?;
        let token = stored_token(&self.pool).await.ok_or(TransportError::SignInRequired)?;
        let client = client_builder().connect_timeout(Duration::from_secs(15)).build().map_err(|e| TransportError::Network(e.to_string()))?;
        let mut rb = client.request(method, format!("{base}{path}")).bearer_auth(&token).timeout(Duration::from_secs(60));
        if let Some(d) = device {
            rb = rb.header("X-Skjald-Device", d);
        }
        if let Some(b) = body {
            rb = rb.json(b);
        }
        let res = rb.send().await.map_err(|e| TransportError::Network(e.to_string()))?;
        let status = res.status();
        if status == StatusCode::UNAUTHORIZED && token_kind(&self.pool).await.as_deref() == Some(KIND_SESSION) {
            log::warn!("sync: the service refused the session token, signing out on this device");
            let _ = clear_session(&self.pool).await;
            return Err(TransportError::SignInRequired);
        }
        let retry_after = res.headers().get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
        let text = res.text().await.map_err(|e| TransportError::Network(e.to_string()))?;
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.is_success() || status == StatusCode::NOT_MODIFIED {
            return Ok((status, json, retry_after));
        }
        let s = |k: &str| json.get(k).and_then(Value::as_str).map(str::to_string);
        Err(TransportError::Http {
            status: status.as_u16(),
            // Never the body of an unexpected page (a proxy's HTML): only the service's own fields.
            code: s("code").unwrap_or_else(|| format!("http_{}", status.as_u16())),
            message: s("error").unwrap_or_default(),
            retry_after: json.get("retryAfterSeconds").and_then(Value::as_u64).or(retry_after),
            frozen_until: s("frozenUntil"),
            export_until: s("exportUntil"),
        })
    }
}

fn device_from(v: &Value) -> RemoteDevice {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let o = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    RemoteDevice {
        id: s("id"),
        name: s("name"),
        platform: s("platform"),
        app_version: s("appVersion"),
        last_seen_at: o("lastSeenAt"),
        current: v.get("current").and_then(Value::as_bool).unwrap_or(false),
        sync_enabled_at: o("syncEnabledAt"),
    }
}

fn bad_answer(what: &str) -> TransportError {
    TransportError::Http { status: 502, code: "bad_answer".into(), message: format!("Unexpected answer from the service ({what})."), retry_after: None, frozen_until: None, export_until: None }
}

#[async_trait]
impl Transport for HttpTransport {
    async fn account_id(&self) -> Result<String, TransportError> {
        let (_, v, _) = self.call(Method::GET, "/v1/me", None, None).await?;
        v.pointer("/account/id").and_then(Value::as_str).map(str::to_string).ok_or_else(|| TransportError::Http {
            status: 403,
            code: "account_required".into(),
            message: "Sync needs a signed-in account.".into(),
            retry_after: None,
            frozen_until: None,
            export_until: None,
        })
    }

    async fn register_device(&self, name: &str, platform: &str, app_version: &str) -> Result<RemoteDevice, TransportError> {
        let body = json!({ "name": name, "platform": platform, "appVersion": app_version });
        let (_, v, _) = self.call(Method::POST, "/v1/devices", None, Some(&body)).await?;
        v.get("device").map(device_from).filter(|d| !d.id.is_empty()).ok_or_else(|| bad_answer("device"))
    }

    async fn list_devices(&self, _device: &str) -> Result<Vec<RemoteDevice>, TransportError> {
        let (_, v, _) = self.call(Method::GET, "/v1/devices", None, None).await?;
        Ok(v.get("devices").and_then(Value::as_array).map(|a| a.iter().map(device_from).collect()).unwrap_or_default())
    }

    async fn revoke_device(&self, _device: &str, target: &str) -> Result<(), TransportError> {
        self.call(Method::DELETE, &format!("/v1/devices/{target}"), None, None).await.map(|_| ())
    }

    async fn pull(&self, device: &str, since: &str, limit: u32) -> Result<PullPage, TransportError> {
        let (status, v, _) = self.call(Method::GET, &format!("/v1/sync/changes?since={since}&limit={limit}"), Some(device), None).await?;
        if status == StatusCode::NO_CONTENT {
            return Ok(PullPage { changes: vec![], cursor: since.to_string(), has_more: false, snapshot_required: false });
        }
        let mut changes = Vec::new();
        for c in v.get("changes").and_then(Value::as_array).ok_or_else(|| bad_answer("changes"))? {
            let s = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_string);
            let ciphertext = B64.decode(s("ciphertext").unwrap_or_default()).map_err(|_| bad_answer("ciphertext"))?;
            changes.push(RemoteChange {
                object_id: s("objectId").ok_or_else(|| bad_answer("objectId"))?,
                kind: s("kind").ok_or_else(|| bad_answer("kind"))?,
                hlc: s("hlc").ok_or_else(|| bad_answer("hlc"))?,
                deleted: c.get("deleted").and_then(Value::as_bool).unwrap_or(false),
                ciphertext,
                seq: c.get("seq").and_then(Value::as_i64).unwrap_or(0),
            });
        }
        Ok(PullPage {
            changes,
            cursor: v.get("cursor").and_then(Value::as_str).unwrap_or(since).to_string(),
            has_more: v.get("hasMore").and_then(Value::as_bool).unwrap_or(false),
            snapshot_required: v.get("snapshotRequired").and_then(Value::as_bool).unwrap_or(false),
        })
    }

    async fn push(&self, device: &str, changes: &[PushChange]) -> Result<PushResponse, TransportError> {
        let body = json!({ "changes": changes.iter().map(|c| {
            let mut o = json!({ "objectId": c.object_id, "kind": c.kind, "hlc": c.hlc, "deleted": c.deleted });
            if !c.deleted {
                o["ciphertext"] = Value::String(B64.encode(&c.ciphertext));
            }
            o
        }).collect::<Vec<_>>() });
        let (_, v, _) = self.call(Method::POST, "/v1/sync/changes", Some(device), Some(&body)).await?;
        let mut results = Vec::new();
        for r in v.get("results").and_then(Value::as_array).ok_or_else(|| bad_answer("results"))? {
            let s = |k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
            results.push(PushResult {
                object_id: s("objectId").unwrap_or_default(),
                hlc: s("hlc").unwrap_or_default(),
                status: match s("status").as_deref() {
                    Some("accepted") => PushStatus::Accepted,
                    Some("duplicate") => PushStatus::Duplicate,
                    Some("superseded") => PushStatus::Superseded,
                    _ => PushStatus::Rejected,
                },
                seq: r.get("seq").and_then(Value::as_i64),
                code: s("code"),
                stored_hlc: s("storedHlc"),
            });
        }
        Ok(PushResponse { results, cursor: v.get("cursor").and_then(Value::as_str).unwrap_or("0").to_string() })
    }

    async fn status(&self, device: &str) -> Result<ServerStatus, TransportError> {
        let (_, v, _) = self.call(Method::GET, "/v1/sync/status", Some(device), None).await?;
        let n = |k: &str| v.get(k).and_then(Value::as_i64);
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        Ok(ServerStatus {
            object_count: n("objectCount").unwrap_or(0),
            bytes_stored: n("bytesStored").unwrap_or(0),
            byte_ceiling: n("byteCeiling"),
            sync_hours: n("syncHours"),
            frozen_until: s("frozenUntil"),
            export_until: s("exportUntil"),
            cursor: s("cursor").unwrap_or_else(|| "0".into()),
            device_count: n("deviceCount").unwrap_or(0),
        })
    }

    async fn put_keyring(&self, device: &str, keyring: &Keyring) -> Result<(), TransportError> {
        let body = json!({
            "keyringVersion": keyring.version.max(1),
            "wrappedKeyBlobs": keyring.blobs.iter().map(|(id, blob)| json!({ "keyId": id, "wrapped": B64.encode(blob) })).collect::<Vec<_>>(),
        });
        self.call(Method::PUT, "/v1/sync/keyring", Some(device), Some(&body)).await.map(|_| ())
    }

    async fn get_keyring(&self, device: &str) -> Result<Option<Keyring>, TransportError> {
        match self.call(Method::GET, "/v1/sync/keyring", Some(device), None).await {
            Ok((_, v, _)) => {
                let mut blobs = Vec::new();
                for b in v.get("wrappedKeyBlobs").and_then(Value::as_array).ok_or_else(|| bad_answer("keyring"))? {
                    let id = b.get("keyId").and_then(Value::as_str).ok_or_else(|| bad_answer("keyId"))?.to_string();
                    let wrapped = B64.decode(b.get("wrapped").and_then(Value::as_str).unwrap_or_default()).map_err(|_| bad_answer("wrapped"))?;
                    blobs.push((id, wrapped));
                }
                Ok(Some(Keyring { version: v.get("keyringVersion").and_then(Value::as_u64).unwrap_or(1) as u32, blobs }))
            }
            Err(TransportError::Http { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn delete_data(&self, device: &str) -> Result<(), TransportError> {
        self.call(Method::DELETE, "/v1/sync/data", Some(device), Some(&json!({ "confirm": "delete synced copy" }))).await.map(|_| ())
    }

    async fn enable(&self, device: &str) -> Result<(), TransportError> {
        self.call(Method::POST, "/v1/sync/enable", Some(device), Some(&json!({}))).await.map(|_| ())
    }
}
