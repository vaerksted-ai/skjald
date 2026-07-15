use anyhow::Result;

use crate::meeting_detector::types::RawWindowInfo;

/// Linux is out of scope for this pass. Returns no windows so the poller simply never
/// matches anything, while keeping the `cfg` matrix buildable.
pub fn enumerate_windows() -> Result<Vec<RawWindowInfo>> {
    Ok(Vec::new())
}
