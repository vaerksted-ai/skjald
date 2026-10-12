//! What the engine needs from the service, as a trait, and the typed errors it can answer with.
//!
//! The real implementation is [`super::transport_http::HttpTransport`] (the existing Skjald Cloud
//! session over `/v1/sync/*` and `/v1/devices`, contract v4). Tests use [`super::fake::MemoryService`],
//! an in-memory service that follows the same accept rule, so the engine is exercised without a network.

use async_trait::async_trait;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteChange {
    pub object_id: String,
    pub kind: String,
    pub hlc: String,
    pub deleted: bool,
    pub ciphertext: Vec<u8>,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullPage {
    pub changes: Vec<RemoteChange>,
    pub cursor: String,
    pub has_more: bool,
    /// The cursor is older than the service can serve: pull again from the start and merge.
    pub snapshot_required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushChange {
    pub object_id: String,
    pub kind: String,
    pub hlc: String,
    pub deleted: bool,
    pub ciphertext: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushStatus {
    Accepted,
    Duplicate,
    Superseded,
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushResult {
    pub object_id: String,
    pub hlc: String,
    pub status: PushStatus,
    pub seq: Option<i64>,
    /// Why a record was rejected (`quota_bytes`, `clock_ahead`, ...).
    pub code: Option<String>,
    pub stored_hlc: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushResponse {
    pub results: Vec<PushResult>,
    pub cursor: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerStatus {
    pub object_count: i64,
    pub bytes_stored: i64,
    pub byte_ceiling: Option<i64>,
    /// The plan's cap in hours of meeting; `None` without a sync plan.
    pub sync_hours: Option<i64>,
    pub frozen_until: Option<String>,
    pub export_until: Option<String>,
    pub cursor: String,
    pub device_count: i64,
}

/// The code-wrapped data key (contract section 13). Opaque to the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyring {
    pub version: u32,
    /// `(key id, wrapped blob)`.
    pub blobs: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDevice {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub app_version: String,
    pub last_seen_at: Option<String>,
    pub current: bool,
    pub sync_enabled_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// The service could not be reached.
    Network(String),
    /// No session, or the service refused it (401).
    SignInRequired,
    /// The service answered with an error: status, its `code`, a sentence and the fields some codes carry.
    Http { status: u16, code: String, message: String, retry_after: Option<u64>, frozen_until: Option<String>, export_until: Option<String> },
}

impl TransportError {
    pub fn http(status: u16, code: &str) -> Self {
        TransportError::Http { status, code: code.to_string(), message: code.to_string(), retry_after: None, frozen_until: None, export_until: None }
    }
}

#[async_trait]
pub trait Transport: Send + Sync {
    /// The signed-in account (`GET /v1/me`). Its id is part of every record's associated data.
    async fn account_id(&self) -> Result<String, TransportError>;
    async fn register_device(&self, name: &str, platform: &str, app_version: &str) -> Result<RemoteDevice, TransportError>;
    async fn list_devices(&self, device: &str) -> Result<Vec<RemoteDevice>, TransportError>;
    async fn revoke_device(&self, device: &str, target: &str) -> Result<(), TransportError>;
    async fn pull(&self, device: &str, since: &str, limit: u32) -> Result<PullPage, TransportError>;
    async fn push(&self, device: &str, changes: &[PushChange]) -> Result<PushResponse, TransportError>;
    async fn status(&self, device: &str) -> Result<ServerStatus, TransportError>;
    async fn put_keyring(&self, device: &str, keyring: &Keyring) -> Result<(), TransportError>;
    async fn get_keyring(&self, device: &str) -> Result<Option<Keyring>, TransportError>;
    /// `DELETE /v1/sync/data`: erases the synced copy.
    async fn delete_data(&self, device: &str) -> Result<(), TransportError>;
    /// `POST /v1/sync/enable`: this device turns sync on again after the synced copy was deleted.
    async fn enable(&self, device: &str) -> Result<(), TransportError>;
}
