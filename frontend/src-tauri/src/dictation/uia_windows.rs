//! Windows UI Automation glue for post-dictation correction detection: snapshotting the
//! text of whichever field Skjald just pasted into, and re-reading the same field later so
//! `dictionary::correction::detect_corrections` can diff the two.
//!
//! Every call constructs its own `UIAutomation` client, which initializes COM (MTA) on
//! whatever thread calls it - safe here because callers always run this from a
//! `spawn_blocking` closure, never directly on an async executor thread.

use log::debug;
use uiautomation::patterns::{UITextPattern, UIValuePattern};
use uiautomation::{UIAutomation, UIElement};

pub struct FocusSnapshot {
    pub runtime_id: Vec<i32>,
    pub full_text: String,
}

pub fn snapshot_focused_element() -> Option<FocusSnapshot> {
    let automation = match UIAutomation::new() {
        Ok(a) => a,
        Err(e) => {
            debug!("uia: snapshot: failed to create UIAutomation client: {}", e);
            return None;
        }
    };
    let element = match automation.get_focused_element() {
        Ok(e) => e,
        Err(e) => {
            debug!("uia: snapshot: failed to get focused element: {}", e);
            return None;
        }
    };
    let runtime_id = match element.get_runtime_id() {
        Ok(id) => id,
        Err(e) => {
            debug!("uia: snapshot: failed to get runtime_id: {}", e);
            return None;
        }
    };
    let Some(full_text) = read_element_text(&element) else {
        debug!("uia: snapshot: element exposes neither TextPattern nor ValuePattern (runtime_id={:?})", runtime_id);
        return None;
    };
    debug!(
        "uia: snapshot: captured {} char(s) of text (runtime_id={:?})",
        full_text.chars().count(),
        runtime_id
    );
    Some(FocusSnapshot { runtime_id, full_text })
}

pub fn read_current_text(runtime_id: &[i32]) -> Option<String> {
    let automation = match UIAutomation::new() {
        Ok(a) => a,
        Err(e) => {
            debug!("uia: read: failed to create UIAutomation client: {}", e);
            return None;
        }
    };
    let element = match automation.get_focused_element() {
        Ok(e) => e,
        Err(e) => {
            debug!("uia: read: failed to get focused element: {}", e);
            return None;
        }
    };
    let current_id = match element.get_runtime_id() {
        Ok(id) => id,
        Err(e) => {
            debug!("uia: read: failed to get runtime_id: {}", e);
            return None;
        }
    };
    if current_id.as_slice() != runtime_id {
        // Focus moved to a different field/app since the snapshot - don't diff unrelated
        // content.
        debug!(
            "uia: read: focused element changed since snapshot (was {:?}, now {:?}) - skipping",
            runtime_id, current_id
        );
        return None;
    }
    let text = read_element_text(&element);
    debug!(
        "uia: read: same element as snapshot, text read {}",
        match &text {
            Some(t) => format!("succeeded ({} chars)", t.chars().count()),
            None => "failed (no TextPattern/ValuePattern)".to_string(),
        }
    );
    text
}

/// Full text of a focused element, preferring `TextPattern` (documents, rich text editors)
/// and falling back to `ValuePattern` (simple edit controls that only expose a flat value).
/// Elements exposing neither (canvas-based/custom-rendered editors) yield `None`.
fn read_element_text(element: &UIElement) -> Option<String> {
    if let Ok(text_pattern) = element.get_pattern::<UITextPattern>() {
        if let Ok(text) = text_pattern
            .get_document_range()
            .and_then(|range| range.get_text(-1))
        {
            return Some(text);
        }
    }

    element.get_pattern::<UIValuePattern>().ok()?.get_value().ok()
}
