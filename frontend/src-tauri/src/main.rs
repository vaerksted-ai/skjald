#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use log;
use env_logger;

/// `spec` (a `RUST_LOG` value) with ONNX Runtime kept quiet. It logs every graph
/// optimisation pass at INFO (about a thousand lines per diarization run), which buries
/// everything else, so `ort` stays at WARN unless `spec` says something specific about it.
fn quiet_ort(spec: &str) -> String {
    if spec.trim().is_empty() {
        return "info,ort=warn".to_string();
    }
    let mentions_ort = spec.split(',').any(|directive| {
        let target = directive.split('=').next().unwrap_or("").trim();
        target == "ort" || target.starts_with("ort::")
    });
    if mentions_ort {
        spec.to_string()
    } else {
        format!("{spec},ort=warn")
    }
}

fn main() {
    // A child copy started only to read a permission exits here, before the app starts.
    app_lib::audio::call_audio_permission::answer_preflight_if_asked();

    let spec = std::env::var("RUST_LOG").unwrap_or_default();
    std::env::set_var("RUST_LOG", quiet_ort(&spec));
    env_logger::init();

    // Async logger will be initialized lazily when first needed (after Tauri runtime starts)
    log::info!("Starting application...");
    app_lib::run();
}

#[cfg(test)]
mod tests {
    use super::quiet_ort;

    #[test]
    fn defaults_to_info_with_ort_at_warn() {
        assert_eq!(quiet_ort(""), "info,ort=warn");
        assert_eq!(quiet_ort("  "), "info,ort=warn");
    }

    #[test]
    fn adds_ort_at_warn_to_a_user_filter() {
        assert_eq!(quiet_ort("debug"), "debug,ort=warn");
        assert_eq!(quiet_ort("app_lib::audio=debug"), "app_lib::audio=debug,ort=warn");
    }

    #[test]
    fn leaves_a_filter_that_names_ort_alone() {
        assert_eq!(quiet_ort("info,ort=debug"), "info,ort=debug");
        assert_eq!(quiet_ort("ort::logging=info"), "ort::logging=info");
    }

    #[test]
    fn does_not_mistake_other_targets_for_ort() {
        // "import" and "sort" contain "ort" but are not the ort crate.
        assert_eq!(quiet_ort("app_lib::audio::import=debug"), "app_lib::audio::import=debug,ort=warn");
        assert_eq!(quiet_ort("sort=trace"), "sort=trace,ort=warn");
    }
}
