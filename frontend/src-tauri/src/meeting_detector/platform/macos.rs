// Window enumeration via `CGWindowListCopyWindowInfo`. Not wrapped by the `core-graphics`
// crate, so this declares the raw CoreGraphics FFI directly and parses the returned
// CFArray<CFDictionary> with `core-foundation`'s typed wrappers.
//
// NOTE: this file has not been compiled/exercised on macOS in this session (implemented
// on a Windows dev machine per the meeting-detector plan) - verify against a real build
// before relying on it, per the plan's "heuristic accuracy is unverified" limitation.

use std::os::raw::c_void;

use anyhow::Result;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;

use crate::meeting_detector::types::RawWindowInfo;

type CGWindowListOption = u32;
type CGWindowId = u32;

const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: CGWindowListOption = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: CGWindowListOption = 1 << 4;
const K_CG_NULL_WINDOW_ID: CGWindowId = 0;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: CGWindowListOption, relative_to_window: CGWindowId) -> CFArrayRef;
}

/// Enumerates on-screen windows. Window titles (`kCGWindowName`) are omitted by the OS
/// entirely when Screen Recording permission hasn't been granted - see
/// `signatures::degraded_title_access`, which the detector uses to notice and degrade
/// gracefully rather than this function trying to detect/request permission itself.
pub fn enumerate_windows() -> Result<Vec<RawWindowInfo>> {
    let option = K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS;

    let array_ref = unsafe { CGWindowListCopyWindowInfo(option, K_CG_NULL_WINDOW_ID) };
    if array_ref.is_null() {
        return Ok(Vec::new());
    }

    let array: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(array_ref) };
    let mut windows = Vec::with_capacity(array.len() as usize);

    for item in array.iter() {
        // `core-foundation` 0.9 only implements `ConcreteCFType` for the untyped
        // dictionary, so the type check has to go through that and the result is then
        // re-wrapped with the key/value types the helpers below expect.
        let Some(untyped) = item.downcast::<CFDictionary<*const c_void, *const c_void>>() else {
            continue;
        };
        let dict: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(untyped.as_concrete_TypeRef()) };

        // A window entry lacking a window number is anomalous - use its presence as a
        // validity gate even though the number itself is otherwise unused.
        if dict_number(&dict, "kCGWindowNumber").is_none() {
            continue;
        }

        let owner_name = dict_string(&dict, "kCGWindowOwnerName");
        let title = dict_string(&dict, "kCGWindowName");

        if owner_name.is_none() && title.is_none() {
            continue;
        }

        windows.push(RawWindowInfo {
            process_or_owner_name: owner_name,
            title,
        });
    }

    Ok(windows)
}

fn dict_string(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<String> {
    let key = CFString::new(key);
    dict.find(&key).and_then(|value| value.downcast::<CFString>().map(|s| s.to_string()))
}

fn dict_number(dict: &CFDictionary<CFString, CFType>, key: &str) -> Option<i64> {
    let key = CFString::new(key);
    dict.find(&key).and_then(|value| value.downcast::<CFNumber>().and_then(|n| n.to_i64()))
}
