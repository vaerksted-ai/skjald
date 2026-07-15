use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use anyhow::Result;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::meeting_detector::types::{RawWindowInfo, WindowId};

/// Enumerates top-level visible windows via `EnumWindows`, resolving each window's title
/// and owning process name. Best-effort: a window that fails to yield either a title or a
/// process name (e.g. permission-restricted process) is simply skipped, never causes a
/// hard error.
pub fn enumerate_windows() -> Result<Vec<RawWindowInfo>> {
    let mut windows: Vec<RawWindowInfo> = Vec::new();

    unsafe {
        let lparam = LPARAM(&mut windows as *mut Vec<RawWindowInfo> as isize);
        let _ = EnumWindows(Some(enum_windows_callback), lparam);
    }

    Ok(windows)
}

unsafe extern "system" fn enum_windows_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }

    let title = window_title(hwnd);
    let process_name = process_name_for_window(hwnd);

    // Nothing to match a meeting signature against - skip.
    if title.is_none() && process_name.is_none() {
        return BOOL(1);
    }

    let windows = &mut *(lparam.0 as *mut Vec<RawWindowInfo>);
    windows.push(RawWindowInfo {
        window_id: WindowId::Windows(hwnd.0 as isize),
        process_or_owner_name: process_name,
        title,
    });

    BOOL(1)
}

fn window_title(hwnd: HWND) -> Option<String> {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }

        let mut buffer = vec![0u16; (len + 1) as usize];
        let copied = GetWindowTextW(hwnd, &mut buffer);
        if copied <= 0 {
            return None;
        }
        buffer.truncate(copied as usize);

        let text = OsString::from_wide(&buffer).to_string_lossy().into_owned();
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }
}

fn process_name_for_window(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return None;
        }

        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; MAX_PATH as usize];
        let mut size = buffer.len() as u32;
        let query_result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        );
        let _ = CloseHandle(process);

        if query_result.is_err() || size == 0 {
            return None;
        }

        let full_path = OsString::from_wide(&buffer[..size as usize])
            .to_string_lossy()
            .into_owned();

        full_path.rsplit(['\\', '/']).next().map(|s| s.to_string())
    }
}
