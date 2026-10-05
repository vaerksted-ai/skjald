//! A one-line reason from a destination's error response, for the New webhook
//! form's test result.
//!
//! A bare `404 Not Found` says nothing about *why*: a mistyped URL and a
//! receiver that knows the URL but isn't ready for it look identical. Most
//! receivers do say (`{"error":{"message":"Unknown webhook"}}`), so the test
//! shows that sentence under the status line.

/// Bytes of an error body read at all; a test send should not pull a page.
pub const MAX_BODY_BYTES: usize = 4096;

const MAX_DETAIL_CHARS: usize = 160;

/// The reason an error response gave, or `None` when it gave nothing worth
/// showing (empty, or an HTML error page from a proxy or CDN).
///
/// JSON bodies are searched for the message the common API shapes carry
/// (`error.message`, `error` as a string, `message`, `detail`), followed by an
/// `error.suggestion` when there is one. Anything else is shown as plain
/// text, whitespace collapsed and cut to one short line.
pub fn error_detail(body: &str) -> Option<String> {
    let body = body.trim();
    if body.is_empty() {
        return None;
    }

    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(found) = message_from_json(&value) {
            return Some(one_line(&found));
        }
    }

    if body.starts_with('<') {
        return None;
    }
    Some(one_line(body))
}

fn message_from_json(value: &serde_json::Value) -> Option<String> {
    let error = value.get("error");
    let message = error
        .and_then(|e| e.get("message"))
        .or(error.filter(|e| e.is_string()))
        .or_else(|| value.get("message"))
        .or_else(|| value.get("detail"))
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|m| !m.is_empty())?;

    let suggestion = error
        .and_then(|e| e.get("suggestion"))
        .and_then(|s| s.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    Some(match suggestion {
        Some(s) => format!("{message} {s}"),
        None => message.to_owned(),
    })
}

fn one_line(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= MAX_DETAIL_CHARS {
        return collapsed;
    }
    let cut: String = collapsed.chars().take(MAX_DETAIL_CHARS).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_maskins_error_envelope() {
        let body = r#"{"error":{"code":"NOT_FOUND","message":"Unknown webhook"}}"#;
        assert_eq!(error_detail(body).as_deref(), Some("Unknown webhook"));
    }

    #[test]
    fn appends_the_suggestion_when_there_is_one() {
        let body = r#"{"error":{"code":"CONFLICT","message":"Waiting for the signing secret.","suggestion":"Paste it in Maskin."}}"#;
        assert_eq!(
            error_detail(body).as_deref(),
            Some("Waiting for the signing secret. Paste it in Maskin.")
        );
    }

    #[test]
    fn reads_the_other_common_json_shapes() {
        assert_eq!(error_detail(r#"{"error":"Bad signature"}"#).as_deref(), Some("Bad signature"));
        assert_eq!(error_detail(r#"{"message":"Nope"}"#).as_deref(), Some("Nope"));
        assert_eq!(error_detail(r#"{"detail":"Not found."}"#).as_deref(), Some("Not found."));
    }

    #[test]
    fn plain_text_is_shown_on_one_line() {
        assert_eq!(
            error_detail("  no such\n  route \n").as_deref(),
            Some("no such route")
        );
    }

    #[test]
    fn json_without_a_known_message_falls_back_to_the_text() {
        assert_eq!(error_detail(r#"{"status":404}"#).as_deref(), Some(r#"{"status":404}"#));
    }

    #[test]
    fn an_empty_message_falls_through_to_the_text() {
        let body = r#"{"error":{"message":""}}"#;
        assert_eq!(error_detail(body).as_deref(), Some(body));
    }

    #[test]
    fn nothing_to_show_for_empty_bodies_and_html_pages() {
        assert_eq!(error_detail(""), None);
        assert_eq!(error_detail("  \n"), None);
        assert_eq!(error_detail("<!doctype html><title>404</title><h1>Not Found</h1>"), None);
    }

    #[test]
    fn long_text_is_cut_on_a_char_boundary() {
        let detail = error_detail(&"æ".repeat(500)).unwrap();
        assert_eq!(detail.chars().count(), MAX_DETAIL_CHARS + 1);
        assert!(detail.ends_with('…'));
    }
}
