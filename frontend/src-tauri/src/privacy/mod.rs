//! Privacy & data: erasure requests, the processing record, and per-session
//! audit trails. Everything here runs on the device.
//!
//! - [`matching`]: finding a name in text (pure)
//! - [`files`]: what an erasure does to a session's folder
//! - [`erasure`]: `api_erasure_search`, `api_erasure_apply`, `api_list_erasure_receipts`
//! - [`record`]: `api_get_processing_record`
//! - [`audit`]: `api_get_audit_trail`
//! - [`wipe`]: `api_delete_everything`

pub mod audit;
pub mod erasure;
pub mod files;
pub mod matching;
pub mod record;
pub mod wipe;

pub(crate) use crate::retention::inside_roots;

use chrono::{DateTime, NaiveDateTime, Utc};

/// A timestamp as this app stores them: RFC3339 (`2026-09-30T14:02:00+00:00`),
/// or the space-separated form sqlx writes for `DateTime<Utc>` binds
/// (`2026-09-30 14:02:00.123456+00:00`), or the same without an offset (UTC).
pub(crate) fn parse_ts(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    DateTime::parse_from_rfc3339(s)
        .or_else(|_| DateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f%:z"))
        .map(|d| d.with_timezone(&Utc))
        .ok()
        .or_else(|| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f").ok().map(|n| n.and_utc()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_shapes_the_app_stores() {
        for s in [
            "2026-09-30T14:02:00+00:00",
            "2026-09-30T14:02:00Z",
            "2026-09-30 14:02:00+00:00",
            "2026-09-30 14:02:00.123456+00:00",
            "2026-09-30 14:02:00",
        ] {
            let d = parse_ts(s).unwrap_or_else(|| panic!("{s}"));
            assert_eq!(d.format("%H:%M").to_string(), "14:02", "{s}");
        }
        assert!(parse_ts("yesterday").is_none());
    }
}
