use anyhow::Result;

use crate::meeting_detector::types::RawWindowInfo;

/// iOS's sandboxed, single-foreground-app model has no API to enumerate other apps'
/// windows, so background meeting detection can never find anything here. Kept only so
/// the `cfg` matrix stays buildable.
pub fn enumerate_windows() -> Result<Vec<RawWindowInfo>> {
    Ok(Vec::new())
}
