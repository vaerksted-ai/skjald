//! The on-device outcome model ("Built-in AI"): its catalogue (`models`) and the manager that
//! lists, downloads, cancels and deletes the GGUF files (`manager`). Moved from the Tauri crate's
//! `summary::summary_engine`; inference stays there (the sidecar) or in Swift (iOS).

pub mod manager;
pub mod models;

use crate::host::Host;
use manager::{DownloadProgress, ModelManager, ModelStatus};
use serde_json::json;

const QWEN35_4B_RECOMMENDED_RAM_GB: u64 = 14;

/// Higher is better; used to pick the best model already on disk.
pub fn summary_model_priority(model_name: &str) -> u8 {
    match model_name {
        "qwen3.5:4b" => 4,
        "qwen3.5:2b" => 3,
        "gemma3:4b" => 2,
        "gemma3:1b" => 1,
        _ => 0,
    }
}

/// Desktop: by system RAM in GB.
pub fn recommend_summary_model(_is_macos: bool, system_ram_gb: u64) -> &'static str {
    if system_ram_gb >= QWEN35_4B_RECOMMENDED_RAM_GB {
        "qwen3.5:4b"
    } else {
        "qwen3.5:2b"
    }
}

/// iPhone and iPad: the model runs inside the app, whose memory ceiling is
/// well under the device's RAM (jetsam), and next to the speech model. RAM is
/// in MiB because devices report less than their marketed size: a "6 GB"
/// iPhone has about 5.6 GiB.
pub fn recommend_ios_summary_model(ram_mib: u64) -> &'static str {
    if ram_mib >= IOS_RAM_8GB_MIB {
        "qwen3.5:4b" // 8 GB devices
    } else if ram_mib >= IOS_RAM_6GB_MIB {
        "qwen3.5:2b" // 6 GB devices
    } else {
        "gemma3:1b" // 3-4 GB devices
    }
}

/// What an "8 GB" device reports, at least (the 4B tier of `recommend_ios_summary_model`).
pub const IOS_RAM_8GB_MIB: u64 = 7 * 1024;
/// What a "6 GB" device reports, at least (the 2B tier).
pub const IOS_RAM_6GB_MIB: u64 = 5 * 1024;

/// The least RAM (MiB, as the device reports it) an outcome model is offered on, or `None` for one
/// that runs on any supported device. These are the tiers `recommend_ios_summary_model` recommends
/// at, not measured limits: a 4B model (2.4 to 2.6 GB on disk) is the 8 GB tier, the 2B the 6 GB
/// tier. The Models page dims a model below its tier and says why.
pub fn ios_min_ram_mib(model_name: &str) -> Option<u64> {
    match model_name {
        "qwen3.5:4b" | "gemma3:4b" => Some(IOS_RAM_8GB_MIB),
        "qwen3.5:2b" => Some(IOS_RAM_6GB_MIB),
        _ => None,
    }
}

/// Where the manager keeps its files: `<app data>/models/summary`.
pub fn models_dir(host: &dyn Host) -> std::path::PathBuf {
    host.app_data_dir().join("models").join("summary")
}

/// A scanned manager for the app's models directory.
pub async fn open_manager(host: &dyn Host) -> anyhow::Result<ModelManager> {
    let manager = ModelManager::new_with_models_dir(Some(models_dir(host)))?;
    manager.init().await?;
    Ok(manager)
}

/// Downloads a model and pushes `builtin-ai-download-progress` events, exactly as the Tauri
/// command does: "downloading" while it runs, "completed" only after validation, "error" with the
/// message on a real failure, and nothing for a cancellation (the cancel command announces that).
pub async fn download_with_events(
    manager: &ModelManager,
    host: &dyn Host,
    model_name: &str,
) -> Result<(), String> {
    // The callback must be 'static + Send, so it cannot borrow `host`; progress goes through a
    // channel the loop below drains into `host.emit`.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DownloadProgress>();
    let progress_callback = Box::new(move |progress: DownloadProgress| {
        let _ = tx.send(progress);
    });

    let download = manager.download_model_detailed(model_name, Some(progress_callback));
    tokio::pin!(download);
    let result = loop {
        tokio::select! {
            biased;
            Some(progress) = rx.recv() => emit_downloading(host, model_name, &progress),
            result = &mut download => break result,
        }
    };
    // Anything queued before the download finished.
    while let Ok(progress) = rx.try_recv() {
        emit_downloading(host, model_name, &progress);
    }

    match result {
        Ok(()) => {
            host.emit(
                "builtin-ai-download-progress",
                json!({
                    "model": model_name,
                    "progress": 100,
                    "downloaded_mb": 0,
                    "total_mb": 0,
                    "speed_mbps": 0,
                    "status": "completed"
                }),
            );
            Ok(())
        }
        Err(e) => {
            let message = e.to_string();
            if !message.starts_with("CANCELLED:") {
                host.emit(
                    "builtin-ai-download-progress",
                    json!({
                        "model": model_name,
                        "progress": 0,
                        "downloaded_mb": 0,
                        "total_mb": 0,
                        "speed_mbps": 0,
                        "status": "error",
                        "error": message
                    }),
                );
            }
            Err(message)
        }
    }
}

fn emit_downloading(host: &dyn Host, model_name: &str, progress: &DownloadProgress) {
    host.emit(
        "builtin-ai-download-progress",
        json!({
            "model": model_name,
            "progress": progress.percent,
            "downloaded_mb": progress.downloaded_mb,
            "total_mb": progress.total_mb,
            "speed_mbps": progress.speed_mbps,
            "status": "downloading"
        }),
    );
}

/// The best model already on disk (by `summary_model_priority`), after a fresh scan.
pub async fn best_available_model(manager: &ModelManager) -> anyhow::Result<Option<String>> {
    manager.scan_models().await?;
    Ok(manager
        .list_models()
        .await
        .iter()
        .filter(|m| matches!(m.status, ModelStatus::Available))
        .max_by_key(|m| summary_model_priority(&m.name))
        .map(|m| m.name.clone()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn ios_minimums_follow_the_recommendation_tiers() {
        use super::*;
        // Whatever is recommended at a RAM size is also offered there.
        for ram in [3800u64, 5700, 7800] {
            let recommended = recommend_ios_summary_model(ram);
            assert!(ios_min_ram_mib(recommended).map_or(true, |min| ram >= min), "{recommended} at {ram} MiB");
        }
        assert_eq!(ios_min_ram_mib("qwen3.5:4b"), Some(IOS_RAM_8GB_MIB));
        assert_eq!(ios_min_ram_mib("gemma3:4b"), Some(IOS_RAM_8GB_MIB));
        assert_eq!(ios_min_ram_mib("qwen3.5:2b"), Some(IOS_RAM_6GB_MIB));
        assert_eq!(ios_min_ram_mib("gemma3:1b"), None);
        assert_eq!(ios_min_ram_mib("unknown"), None);
    }

    use super::*;

    #[test]
    fn recommended_summary_model_uses_qwen2b_below_effective_16gb_floor() {
        assert_eq!(recommend_summary_model(true, 13), "qwen3.5:2b");
        assert_eq!(recommend_summary_model(false, 13), "qwen3.5:2b");
    }

    #[test]
    fn recommended_summary_model_uses_qwen4b_at_effective_16gb_floor() {
        assert_eq!(recommend_summary_model(true, 14), "qwen3.5:4b");
        assert_eq!(recommend_summary_model(false, 14), "qwen3.5:4b");
    }

    #[test]
    fn ios_summary_model_follows_reported_ram() {
        // Reported sizes, which run under the marketed ones.
        assert_eq!(recommend_ios_summary_model(2_900), "gemma3:1b"); // iPhone SE 3 GB
        assert_eq!(recommend_ios_summary_model(3_700), "gemma3:1b"); // 4 GB
        assert_eq!(recommend_ios_summary_model(5_700), "qwen3.5:2b"); // 6 GB
        assert_eq!(recommend_ios_summary_model(7_600), "qwen3.5:4b"); // 8 GB
    }

    #[test]
    fn priority_orders_the_lineup() {
        assert!(summary_model_priority("qwen3.5:4b") > summary_model_priority("qwen3.5:2b"));
        assert_eq!(summary_model_priority("unknown"), 0);
    }
}
