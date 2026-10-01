//! Whether there is room left to keep recording ("Storage almost full").
//!
//! The thresholds and wording live with the screen (`recordingNotices`, ported to Swift); the
//! core only reports what it can see. Same shape as the Tauri `recording_storage_status`.

use std::path::Path;

/// Bytes free where `path` lives. The folder may not exist yet, so the nearest existing parent is
/// asked. `None` when the system would not say.
#[cfg(unix)]
pub fn free_bytes_at(path: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let mut dir = path.to_path_buf();
    while !dir.exists() {
        if !dir.pop() {
            break;
        }
    }
    let c = CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid NUL-terminated path and `stat` is a zeroed out-parameter.
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    Some((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

#[cfg(not(unix))]
pub fn free_bytes_at(_path: &Path) -> Option<u64> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_asks_its_nearest_parent() {
        let dir = tempfile::tempdir().unwrap();
        let free = free_bytes_at(&dir.path().join("not").join("yet"));
        assert!(free.is_some_and(|b| b > 0));
    }
}
