//! The calendar sign-in keys of this desktop build.
//!
//! A Mac app opened from Finder or a Windows app opened from the Start menu has no shell
//! environment, so reading the keys only at run time leaves every release build without them.
//! `build.rs` therefore bakes them in when the app is compiled (from the build environment, or
//! from the gitignored `desktop-secrets.env`), and the run-time environment still works as a
//! fallback for `cargo run` and `pnpm tauri dev`. iOS has its own path (`ios_client_id`).

/// The compiled-in value wins; the run-time environment is the fallback. A blank value counts as
/// missing, so an empty secret in CI reads as "not set" rather than as a broken sign-in.
fn pick(compiled: Option<&str>, runtime: Option<String>) -> Option<String> {
    compiled
        .map(str::to_string)
        .into_iter()
        .chain(runtime)
        .map(|v| v.trim().to_string())
        .find(|v| !v.is_empty())
}

pub fn google_client_id() -> Option<String> {
    pick(option_env!("SKJALD_GOOGLE_CLIENT_ID"), std::env::var("SKJALD_GOOGLE_CLIENT_ID").ok())
}

pub fn google_client_secret() -> Option<String> {
    pick(
        option_env!("SKJALD_GOOGLE_CLIENT_SECRET"),
        std::env::var("SKJALD_GOOGLE_CLIENT_SECRET").ok(),
    )
}

pub fn microsoft_client_id() -> Option<String> {
    pick(
        option_env!("SKJALD_MICROSOFT_CLIENT_ID"),
        std::env::var("SKJALD_MICROSOFT_CLIENT_ID").ok(),
    )
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn compiled_value_wins_over_the_environment() {
        assert_eq!(pick(Some("built-in"), Some("from-env".into())).as_deref(), Some("built-in"));
    }

    #[test]
    fn environment_is_the_fallback_when_nothing_was_compiled_in() {
        assert_eq!(pick(None, Some("from-env".into())).as_deref(), Some("from-env"));
    }

    #[test]
    fn blank_values_count_as_missing() {
        assert_eq!(pick(Some("  "), Some("from-env".into())).as_deref(), Some("from-env"));
        assert_eq!(pick(Some(""), Some("".into())), None);
        assert_eq!(pick(None, None), None);
    }
}
