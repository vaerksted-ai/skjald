//! Launch and background duties: the retention sweep, resuming webhook deliveries, failing summary
//! attempts a crash left pending, clearing stale transient files. The host calls `run_launch_duties`
//! when the core opens (`Cold`), when the app returns to the foreground and from a once-a-day timer.
//! "Delete audio after the outcome" needs no call: the outcome pipeline runs it (`outcome_env`).

use crate::{SkjaldCore, SkjaldError};
use skjald_core::lifecycle::{self, LaunchKind};
use skjald_core::outcome::OutcomeHooks;
use std::sync::Arc;

/// What moment the host is calling at. Only `Cold` runs every duty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LaunchMoment {
    /// The core was just opened.
    Cold,
    /// The app came back to the foreground.
    Foreground,
    /// The once-a-day timer.
    Daily,
}

impl From<LaunchMoment> for LaunchKind {
    fn from(m: LaunchMoment) -> Self {
        match m {
            LaunchMoment::Cold => LaunchKind::Cold,
            LaunchMoment::Foreground => LaunchKind::Foreground,
            LaunchMoment::Daily => LaunchKind::Daily,
        }
    }
}

/// What the duties did, for a log line.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LaunchDutiesReport {
    /// False when the retention schedule was skipped because it ran recently.
    pub retention_ran: bool,
    pub recordings_deleted: u64,
    pub sessions_deleted: u64,
    pub interrupted_attempts: u64,
    pub stale_diarization: u64,
    pub deliveries_resumed: u64,
    pub transient_files_cleared: bool,
}

impl From<lifecycle::LaunchReport> for LaunchDutiesReport {
    fn from(r: lifecycle::LaunchReport) -> Self {
        LaunchDutiesReport {
            retention_ran: r.retention.is_some(),
            recordings_deleted: r.retention.as_ref().map_or(0, |s| s.recordings_deleted as u64),
            sessions_deleted: r.retention.as_ref().map_or(0, |s| s.sessions_deleted as u64),
            interrupted_attempts: r.interrupted_attempts,
            stale_diarization: r.stale_diarization.len() as u64,
            deliveries_resumed: r.deliveries_resumed as u64,
            transient_files_cleared: r.transient_files_cleared,
        }
    }
}

/// The outcome hooks every write goes through: the host's own (if registered), then "Delete audio
/// after the outcome".
pub(crate) fn with_retention(core: &SkjaldCore, inner: Option<Arc<dyn OutcomeHooks>>) -> Arc<dyn OutcomeHooks> {
    Arc::new(lifecycle::RetentionHooks { inner, roots: core.recordings_roots() })
}

/// Where outcomes are processed, as the processing record may claim it ("device" or "cloud").
pub(crate) async fn effective_process_on(core: &SkjaldCore) -> String {
    lifecycle::effective_process_on(&core.pool).await
}

#[uniffi::export(async_runtime = "tokio")]
impl SkjaldCore {
    /// Runs the launch duties for `moment` and returns what they did. Idempotent and safe to call
    /// often; never fails (a duty that errors is logged and the others run).
    pub async fn run_launch_duties(&self, moment: LaunchMoment) -> LaunchDutiesReport {
        use skjald_core::host::Host;
        lifecycle::run_launch_duties_now(&self.pool, &self.host.app_data_dir(), &self.recordings_roots(), moment.into())
            .await
            .into()
    }

    /// Where outcomes are processed now: "device", or "cloud" once a backend exists and is chosen.
    pub async fn process_on(&self) -> Result<String, SkjaldError> {
        Ok(effective_process_on(self).await)
    }
}
