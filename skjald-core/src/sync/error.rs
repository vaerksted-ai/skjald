//! What can stop a sync run, as types the app can word. **None of them deletes anything**: an error
//! leaves the local data and the queue as they were, and the next run picks up where this one stopped.

use super::crypto::{CryptoError, RecoveryCodeError};
use super::transport::TransportError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncError {
    #[error("Sync is off.")]
    NotEnabled,
    #[error("Meetings recorded before sync was turned on are not synced.")]
    HistoryDisabled,
    #[error("Sign in to Skjald Cloud to sync.")]
    SignInRequired,
    #[error("Sync needs a Skjald Cloud plan.")]
    NoPlan,
    #[error("Your plan has ended, so sync is paused. Your synced data is kept.")]
    Frozen { frozen_until: Option<String>, export_until: Option<String> },
    #[error("This device was removed from your account, so it no longer syncs. Everything here is kept.")]
    DeviceRevoked,
    #[error("The synced copy was deleted. Sync is off on this device; everything here is kept.")]
    SyncErased,
    #[error("Skjald Cloud asked us to wait {retry_after_secs} seconds.")]
    RateLimited { retry_after_secs: u64 },
    #[error("Update Skjald to keep syncing.")]
    UpgradeRequired,
    #[error("Sync is not available on the service right now.")]
    ServiceUnavailable,
    #[error("The account already has the most devices it can have. Remove one first.")]
    DeviceLimit,
    #[error("Your synced storage is full. New meetings stay on this device.")]
    QuotaBytes,
    #[error("Your account holds the most synced items it can. New items stay on this device.")]
    QuotaObjects,
    #[error("This device's clock is too far ahead of the service. Check the date and time.")]
    ClockAhead,
    #[error("Sync needs your recovery code on this device.")]
    NeedsKey,
    #[error("That recovery code does not open your synced data.")]
    WrongRecoveryCode,
    #[error("That is not a recovery code: {0}")]
    BadRecoveryCode(String),
    #[error("Could not reach the service: {0}")]
    Network(String),
    #[error("The service refused the request ({0}).")]
    Service(String),
    #[error("Local database error: {0}")]
    Db(String),
    #[error("Encryption error: {0}")]
    Crypto(String),
    #[error("{0}")]
    Other(String),
}

impl SyncError {
    /// A stable word for the app to branch on.
    pub fn code(&self) -> &'static str {
        match self {
            SyncError::NotEnabled => "not_enabled",
            SyncError::HistoryDisabled => "history_disabled",
            SyncError::SignInRequired => "sign_in_required",
            SyncError::NoPlan => "no_plan",
            SyncError::Frozen { .. } => "sync_frozen",
            SyncError::DeviceRevoked => "device_revoked",
            SyncError::SyncErased => "sync_erased",
            SyncError::RateLimited { .. } => "rate_limited",
            SyncError::UpgradeRequired => "upgrade_required",
            SyncError::ServiceUnavailable => "sync_unavailable",
            SyncError::DeviceLimit => "device_limit",
            SyncError::QuotaBytes => "quota_bytes",
            SyncError::QuotaObjects => "quota_objects",
            SyncError::ClockAhead => "clock_ahead",
            SyncError::NeedsKey => "needs_key",
            SyncError::WrongRecoveryCode => "wrong_recovery_code",
            SyncError::BadRecoveryCode(_) => "bad_recovery_code",
            SyncError::Network(_) => "network",
            SyncError::Service(_) => "service",
            SyncError::Db(_) => "database",
            SyncError::Crypto(_) => "crypto",
            SyncError::Other(_) => "other",
        }
    }

    /// Worth trying again later without anyone doing anything.
    pub fn is_transient(&self) -> bool {
        matches!(self, SyncError::Network(_) | SyncError::RateLimited { .. } | SyncError::ServiceUnavailable | SyncError::Db(_))
    }
}

impl From<sqlx::Error> for SyncError {
    fn from(e: sqlx::Error) -> Self {
        SyncError::Db(e.to_string())
    }
}

impl From<CryptoError> for SyncError {
    fn from(e: CryptoError) -> Self {
        SyncError::Crypto(e.to_string())
    }
}

impl From<RecoveryCodeError> for SyncError {
    fn from(e: RecoveryCodeError) -> Self {
        SyncError::BadRecoveryCode(e.to_string())
    }
}

impl From<TransportError> for SyncError {
    fn from(e: TransportError) -> Self {
        match e {
            TransportError::Network(m) => SyncError::Network(m),
            TransportError::SignInRequired => SyncError::SignInRequired,
            TransportError::Http { status, code, message, retry_after, frozen_until, export_until } => match code.as_str() {
                "no_plan" => SyncError::NoPlan,
                "sync_frozen" => SyncError::Frozen { frozen_until, export_until },
                "device_revoked" | "device_required" => SyncError::DeviceRevoked,
                "sync_erased" => SyncError::SyncErased,
                "rate_limited" => SyncError::RateLimited { retry_after_secs: retry_after.unwrap_or(30) },
                "upgrade_required" => SyncError::UpgradeRequired,
                "sync_unavailable" => SyncError::ServiceUnavailable,
                "device_limit" => SyncError::DeviceLimit,
                "quota_bytes" => SyncError::QuotaBytes,
                "quota_objects" => SyncError::QuotaObjects,
                "clock_ahead" => SyncError::ClockAhead,
                "account_required" => SyncError::SignInRequired,
                _ if status == 401 => SyncError::SignInRequired,
                _ if status == 503 => SyncError::ServiceUnavailable,
                _ if status == 429 => SyncError::RateLimited { retry_after_secs: retry_after.unwrap_or(30) },
                _ => SyncError::Service(if message.is_empty() { code } else { message }),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_codes_become_typed_errors() {
        let http = |status, code: &str| SyncError::from(TransportError::http(status, code));
        assert_eq!(http(402, "no_plan"), SyncError::NoPlan);
        assert_eq!(http(403, "device_revoked"), SyncError::DeviceRevoked);
        assert_eq!(http(410, "sync_erased"), SyncError::SyncErased);
        assert_eq!(http(503, "sync_unavailable"), SyncError::ServiceUnavailable);
        assert_eq!(http(426, "upgrade_required"), SyncError::UpgradeRequired);
        assert_eq!(http(429, "rate_limited"), SyncError::RateLimited { retry_after_secs: 30 });
        assert!(matches!(http(500, "boom"), SyncError::Service(_)));
        let frozen = SyncError::from(TransportError::Http {
            status: 402,
            code: "sync_frozen".into(),
            message: String::new(),
            retry_after: None,
            frozen_until: Some("2027-01-01".into()),
            export_until: None,
        });
        assert_eq!(frozen.code(), "sync_frozen");
        assert!(SyncError::Network("x".into()).is_transient());
        assert!(!SyncError::NoPlan.is_transient());
    }
}
