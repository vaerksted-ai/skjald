//! The processing record: the Tauri command. The record is
//! `skjald_core::settings::privacy::record`; the OS probes stay here.

pub use skjald_core::settings::privacy::record::*;

/// FileVault on a Mac: `Some(true)` / `Some(false)` when `fdesetup` answers,
/// `None` when it cannot be asked.
#[cfg(target_os = "macos")]
fn probe_disk_encryption() -> (Option<bool>, Option<String>) {
    match std::process::Command::new("/usr/bin/fdesetup").arg("isactive").output() {
        Ok(out) => match String::from_utf8_lossy(&out.stdout).trim() {
            "true" => (Some(true), Some("fileVault".to_string())),
            "false" => (Some(false), Some("fileVault".to_string())),
            _ => (None, None),
        },
        Err(_) => (None, None),
    }
}

/// Not probed here: iPhone and iPad are answered by `data_protection` (passcode and Data
/// Protection class), other platforms are not probed.
#[cfg(not(target_os = "macos"))]
fn probe_disk_encryption() -> (Option<bool>, Option<String>) {
    (None, None)
}

fn device_kind(model: &str) -> String {
    let m = model.to_lowercase();
    if m.starts_with("iphone") || m.starts_with("ipod") {
        "iPhone".to_string()
    } else if m.starts_with("ipad") {
        "iPad".to_string()
    } else if cfg!(target_os = "macos") {
        "Mac".to_string()
    } else {
        "computer".to_string()
    }
}

#[tauri::command]
pub async fn api_get_processing_record(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::state::AppState>,
) -> Result<ProcessingRecord, String> {
    let device = crate::webhooks::outcome::device_model();
    let (disk_encrypted, disk_encrypted_by) =
        tokio::task::spawn_blocking(probe_disk_encryption).await.unwrap_or((None, None));
    // iOS: asks now, so the record reflects a passcode removed since launch, and re-applies and
    // re-reads the protection class (idempotent). Elsewhere both are None.
    let (passcode_set, data_protection_verified) = crate::data_protection::probe(&app).await;
    let pool = state.db_manager.pool();
    build_record(
        pool,
        HostFacts {
            device_kind: device_kind(&device),
            device,
            disk_encrypted,
            disk_encrypted_by,
            passcode_set,
            data_protection_verified,
            process_on: crate::cloud_processing::effective(pool).await.as_str().to_string(),
        },
    )
    .await
}
