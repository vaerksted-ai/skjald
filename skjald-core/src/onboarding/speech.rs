//! Speech-model management: what Whisper and Parakeet models exist, which are on disk, and
//! downloading, cancelling, validating and deleting them. Inference (loading a model and
//! transcribing) is not here; the recording workstream owns it.
//!
//! Layout on disk matches the desktop app, so both find each other's files:
//! `<app data>/models/ggml-<name>.bin` for Whisper and
//! `<app data>/models/parakeet/<name>/<artifacts>` for Parakeet.
//!
//! Events carry the names and payloads the Tauri engines emit:
//! Whisper: `model-download-progress {modelName, progress}`, `model-download-complete`,
//! `model-download-error {modelName, error}`.
//! Parakeet: `parakeet-model-download-progress {modelName, progress, downloaded_bytes,
//! total_bytes, downloaded_mb, total_mb, speed_mbps, status}` (status `downloading`, `completed`
//! or `cancelled`), `parakeet-model-download-complete`, `parakeet-model-download-error`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::fs;
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::config::{DEFAULT_PARAKEET_MODEL, WHISPER_MODEL_CATALOG};
use crate::host::Host;

pub const PROVIDER_WHISPER: &str = "localWhisper";
pub const PROVIDER_PARAKEET: &str = "parakeet";

const WHISPER_BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main";

/// Where a model stands on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SpeechModelStatus {
    Available,
    Missing,
    /// 0 to 100.
    Downloading { percent: u8 },
    /// Present but not the size it should be (a stopped download from an old build, a bad copy).
    Corrupted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechModelInfo {
    /// `localWhisper` or `parakeet`.
    pub provider: String,
    pub name: String,
    pub description: String,
    /// The catalogue's size in MB.
    pub size_mb: u32,
    pub status: SpeechModelStatus,
    pub path: PathBuf,
}

// --- Parakeet catalogue --------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Artifact {
    filename: &'static str,
    exact_bytes: u64,
}

struct ParakeetSpec {
    name: &'static str,
    size_mb: u32,
    description: &'static str,
    base_url: &'static str,
    artifacts: &'static [Artifact],
}

const PARAKEET_V3_ARTIFACTS: &[Artifact] = &[
    Artifact { filename: "encoder-model.int8.onnx", exact_bytes: 652_183_999 },
    Artifact { filename: "decoder_joint-model.int8.onnx", exact_bytes: 18_202_004 },
    Artifact { filename: "nemo128.onnx", exact_bytes: 139_764 },
    Artifact { filename: "vocab.txt", exact_bytes: 93_939 },
];

const PARAKEET_V2_ARTIFACTS: &[Artifact] = &[
    Artifact { filename: "encoder-model.int8.onnx", exact_bytes: 652_184_014 },
    Artifact { filename: "decoder_joint-model.int8.onnx", exact_bytes: 8_998_286 },
    Artifact { filename: "nemo128.onnx", exact_bytes: 139_764 },
    Artifact { filename: "vocab.txt", exact_bytes: 9_384 },
];

const PARAKEET_SPECS: &[ParakeetSpec] = &[
    ParakeetSpec {
        name: DEFAULT_PARAKEET_MODEL,
        size_mb: 670,
        description: "Real time on M4 Max, latest version with int8 quantization",
        base_url: "https://meetily.towardsgeneralintelligence.com/models/parakeet-tdt-0.6b-v3-onnx",
        artifacts: PARAKEET_V3_ARTIFACTS,
    },
    ParakeetSpec {
        name: "parakeet-tdt-0.6b-v2-int8",
        size_mb: 661,
        description: "Previous version with int8 quantization, good balance of speed and accuracy",
        base_url: "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx/resolve/0bbb45a3365852604aef28b538a8f066f4ccaa85",
        artifacts: PARAKEET_V2_ARTIFACTS,
    },
];

fn parakeet_spec(name: &str) -> Option<&'static ParakeetSpec> {
    PARAKEET_SPECS.iter().find(|s| s.name == name)
}

// --- Paths ----------------------------------------------------------------------------------

/// `<app data>/models`
pub fn models_dir(host: &dyn Host) -> PathBuf {
    host.app_data_dir().join("models")
}

fn whisper_file(models_dir: &Path, name: &str) -> PathBuf {
    models_dir.join(format!("ggml-{name}.bin"))
}

fn parakeet_dir(models_dir: &Path, name: &str) -> PathBuf {
    models_dir.join("parakeet").join(name)
}

// --- Active downloads -----------------------------------------------------------------------

struct Active {
    token: CancellationToken,
    percent: u8,
}

fn registry() -> &'static Mutex<HashMap<String, Active>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Active>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(provider: &str, name: &str) -> String {
    format!("{provider}::{name}")
}

fn reserve(provider: &str, name: &str) -> Result<CancellationToken> {
    let mut active = registry().lock().unwrap();
    let k = key(provider, name);
    if active.contains_key(&k) {
        return Err(anyhow!("Download already in progress for model: {name}"));
    }
    let token = CancellationToken::new();
    active.insert(k, Active { token: token.clone(), percent: 0 });
    Ok(token)
}

fn release(provider: &str, name: &str) {
    registry().lock().unwrap().remove(&key(provider, name));
}

fn set_percent(provider: &str, name: &str, percent: u8) {
    if let Some(a) = registry().lock().unwrap().get_mut(&key(provider, name)) {
        a.percent = percent;
    }
}

fn active_percent(provider: &str, name: &str) -> Option<u8> {
    registry().lock().unwrap().get(&key(provider, name)).map(|a| a.percent)
}

/// Whether a download of this model is running.
pub fn is_downloading(provider: &str, name: &str) -> bool {
    active_percent(provider, name).is_some()
}

/// Stops a running download. The partial file is kept so the next attempt resumes. Returns
/// whether there was one to stop.
pub fn cancel_download(provider: &str, name: &str) -> bool {
    match registry().lock().unwrap().get(&key(provider, name)) {
        Some(active) => {
            active.token.cancel();
            true
        }
        None => false,
    }
}

// --- Listing and validation -----------------------------------------------------------------

/// The size a Whisper file must reach to count as complete: 90% of the catalogue size, as the
/// desktop engine judges it.
fn whisper_min_bytes(size_mb: u32) -> u64 {
    ((size_mb as f64 * 0.9) as u64).max(1) * 1024 * 1024
}

fn whisper_status(models_dir: &Path, name: &str, size_mb: u32) -> SpeechModelStatus {
    if let Some(percent) = active_percent(PROVIDER_WHISPER, name) {
        return SpeechModelStatus::Downloading { percent };
    }
    match std::fs::metadata(whisper_file(models_dir, name)) {
        Ok(meta) if meta.len() >= whisper_min_bytes(size_mb) => SpeechModelStatus::Available,
        Ok(meta) if meta.len() > 0 => SpeechModelStatus::Corrupted,
        _ => SpeechModelStatus::Missing,
    }
}

fn parakeet_validate(dir: &Path, artifacts: &[Artifact]) -> bool {
    artifacts.iter().all(|a| {
        std::fs::metadata(dir.join(a.filename)).map(|m| m.len() == a.exact_bytes).unwrap_or(false)
    })
}

fn parakeet_status(models_dir: &Path, spec: &ParakeetSpec) -> SpeechModelStatus {
    if let Some(percent) = active_percent(PROVIDER_PARAKEET, spec.name) {
        return SpeechModelStatus::Downloading { percent };
    }
    let dir = parakeet_dir(models_dir, spec.name);
    if !dir.exists() {
        SpeechModelStatus::Missing
    } else if parakeet_validate(&dir, spec.artifacts) {
        SpeechModelStatus::Available
    } else {
        SpeechModelStatus::Corrupted
    }
}

/// Every Whisper model in the catalogue with its state on disk.
pub fn list_whisper_models(models_dir: &Path) -> Vec<SpeechModelInfo> {
    WHISPER_MODEL_CATALOG
        .iter()
        .map(|&(name, filename, size_mb, _accuracy, _speed, description)| SpeechModelInfo {
            provider: PROVIDER_WHISPER.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            size_mb,
            status: whisper_status(models_dir, name, size_mb),
            path: models_dir.join(filename),
        })
        .collect()
}

/// Every Parakeet model with its state on disk.
pub fn list_parakeet_models(models_dir: &Path) -> Vec<SpeechModelInfo> {
    PARAKEET_SPECS
        .iter()
        .map(|spec| SpeechModelInfo {
            provider: PROVIDER_PARAKEET.to_string(),
            name: spec.name.to_string(),
            description: spec.description.to_string(),
            size_mb: spec.size_mb,
            status: parakeet_status(models_dir, spec),
            path: parakeet_dir(models_dir, spec.name),
        })
        .collect()
}

/// One model's state, or an error for a model the catalogue does not know.
pub fn model_status(models_dir: &Path, provider: &str, name: &str) -> Result<SpeechModelStatus> {
    match provider {
        PROVIDER_WHISPER => list_whisper_models(models_dir)
            .into_iter()
            .find(|m| m.name == name)
            .map(|m| m.status)
            .ok_or_else(|| anyhow!("Unsupported Whisper model: {name}")),
        PROVIDER_PARAKEET => parakeet_spec(name)
            .map(|spec| parakeet_status(models_dir, spec))
            .ok_or_else(|| anyhow!("Unsupported Parakeet model: {name}")),
        other => Err(anyhow!("Unknown speech provider: {other}")),
    }
}

/// Whether the model is usable right now.
pub fn is_model_available(models_dir: &Path, provider: &str, name: &str) -> bool {
    matches!(model_status(models_dir, provider, name), Ok(SpeechModelStatus::Available))
}

/// Whether any Parakeet model is usable (what onboarding asks of the Parakeet engine).
pub fn has_available_parakeet_model(models_dir: &Path) -> bool {
    list_parakeet_models(models_dir).iter().any(|m| m.status == SpeechModelStatus::Available)
}

/// Deletes a model's files. Refuses while it is downloading; a missing model is not an error.
pub async fn delete_model(models_dir: &Path, provider: &str, name: &str) -> Result<()> {
    if is_downloading(provider, name) {
        return Err(anyhow!("Cannot delete model '{name}' while it is downloading"));
    }
    match provider {
        PROVIDER_WHISPER => {
            if !WHISPER_MODEL_CATALOG.iter().any(|m| m.0 == name) {
                return Err(anyhow!("Unsupported Whisper model: {name}"));
            }
            let file = whisper_file(models_dir, name);
            remove_if_exists(&file).await?;
            remove_if_exists(&part_path(&file)).await?;
            Ok(())
        }
        PROVIDER_PARAKEET => {
            parakeet_spec(name).ok_or_else(|| anyhow!("Unsupported Parakeet model: {name}"))?;
            let dir = parakeet_dir(models_dir, name);
            if dir.exists() {
                fs::remove_dir_all(&dir)
                    .await
                    .map_err(|e| anyhow!("Failed to delete directory '{}': {e}", dir.display()))?;
            }
            Ok(())
        }
        other => Err(anyhow!("Unknown speech provider: {other}")),
    }
}

async fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow!("Failed to delete '{}': {e}", path.display())),
    }
}

// --- Downloading ----------------------------------------------------------------------------

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".part");
    dest.with_file_name(name)
}

#[derive(Debug, thiserror::Error)]
#[error("Download cancelled by user")]
struct Cancelled;

fn is_cancelled(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Cancelled>().is_some()
}

/// Feeds byte counts to a throttled reporter.
struct Meter {
    total: u64,
    done: u64,
    started: Instant,
    started_at_bytes: u64,
    last_emit: Instant,
    last_percent: u8,
}

impl Meter {
    fn new(total: u64, already: u64) -> Self {
        Meter {
            total,
            done: already,
            started: Instant::now(),
            started_at_bytes: already,
            last_emit: Instant::now() - Duration::from_secs(10),
            last_percent: 0,
        }
    }

    fn percent(&self) -> u8 {
        if self.total == 0 {
            0
        } else {
            (((self.done as f64 / self.total as f64) * 100.0).min(100.0)) as u8
        }
    }

    fn speed_mbps(&self) -> f64 {
        let secs = self.started.elapsed().as_secs_f64();
        if secs <= 0.0 {
            0.0
        } else {
            ((self.done - self.started_at_bytes) as f64 / (1024.0 * 1024.0)) / secs
        }
    }

    /// Whether a report is due: the percent moved or half a second passed.
    fn due(&mut self) -> bool {
        let p = self.percent();
        if p > self.last_percent || self.last_emit.elapsed() >= Duration::from_millis(500) {
            self.last_percent = p;
            self.last_emit = Instant::now();
            true
        } else {
            false
        }
    }
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("Skjald/", env!("CARGO_PKG_VERSION")))
        .tcp_nodelay(true)
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| anyhow!("Failed to create download client: {e}"))
}

/// Downloads `url` to `dest` through `dest.part`, resuming a partial file when the server allows,
/// and renames it into place when complete. `on_bytes` gets each chunk's length. A cancelled
/// download keeps its `.part` file. `expected_bytes` is the catalogue size (0 when unknown): the
/// host's downloader uses it to decide whether the transfer may start on cellular and fits on disk.
async fn download_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_bytes: u64,
    cancel: &CancellationToken,
    mut on_bytes: impl FnMut(u64),
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).await.map_err(|e| anyhow!("Failed to create models directory: {e}"))?;
    }
    // A release can fetch from our own storage instead of upstream (`crate::mirror`).
    let url = crate::mirror::rewrite(url);

    // On iOS the system's background transfer service does the download, so it goes on with the phone locked.
    if let Some(native) = crate::native_download::downloader() {
        let _ = fs::remove_file(part_path(dest)).await;
        let _ = fs::remove_file(dest).await;
        return match crate::native_download::run(&native, &url, dest, expected_bytes, || cancel.is_cancelled(), &mut on_bytes).await {
            Ok(()) => Ok(()),
            Err(crate::native_download::NativeError::Cancelled) => Err(Cancelled.into()),
            Err(crate::native_download::NativeError::Failed(e)) => Err(anyhow!("{e}")),
        };
    }

    let part = part_path(dest);
    let existing = fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    let mut request = client.get(&url);
    if existing > 0 {
        request = request.header("Range", format!("bytes={existing}-"));
    }
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(Cancelled.into()),
        r = request.send() => r.map_err(|e| anyhow!("Failed to start download: {e}"))?,
    };

    let status = response.status();
    let resuming = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // The partial file is not a prefix of the file (or already whole): start over.
        let _ = fs::remove_file(&part).await;
        return Err(anyhow!("Download failed with status: {status}; the partial file was discarded, try again"));
    }
    if !status.is_success() {
        return Err(anyhow!("Download failed with status: {status}"));
    }

    let mut file = if resuming {
        on_bytes(existing);
        fs::OpenOptions::new().append(true).open(&part).await.map_err(|e| anyhow!("Failed to open file: {e}"))?
    } else {
        fs::File::create(&part).await.map_err(|e| anyhow!("Failed to create file: {e}"))?
    };

    let mut stream = response.bytes_stream();
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = file.flush().await;
                return Err(Cancelled.into());
            }
            next = tokio::time::timeout(Duration::from_secs(30), stream.next()) => next,
        };
        let chunk = match next {
            Err(_) => {
                let _ = file.flush().await;
                return Err(anyhow!("Download timeout - No data received for 30 seconds"));
            }
            Ok(None) => break,
            Ok(Some(Err(e))) => {
                let _ = file.flush().await;
                return Err(anyhow!("Connection interrupted: {e}"));
            }
            Ok(Some(Ok(chunk))) => chunk,
        };
        file.write_all(&chunk).await.map_err(|e| anyhow!("Failed to write file: {e}"))?;
        on_bytes(chunk.len() as u64);
    }
    file.flush().await.map_err(|e| anyhow!("Failed to flush file: {e}"))?;
    drop(file);
    fs::rename(&part, dest).await.map_err(|e| anyhow!("Failed to move file into place: {e}"))?;
    Ok(())
}

/// Every address the speech catalogues download from, in upstream form (`crate::mirror::all_model_urls`).
pub fn catalogue_urls() -> Vec<String> {
    let mut urls: Vec<String> = WHISPER_MODEL_CATALOG.iter().map(|m| format!("{WHISPER_BASE_URL}/{}", m.1)).collect();
    for spec in PARAKEET_SPECS {
        urls.extend(spec.artifacts.iter().map(|a| format!("{}/{}", spec.base_url, a.filename)));
    }
    urls
}

/// Downloads a Whisper model from the catalogue. Returns when it is on disk and validated.
pub async fn download_whisper(host: &dyn Host, name: &str) -> Result<(), String> {
    download_whisper_from(host, name, &format!("{WHISPER_BASE_URL}/ggml-{name}.bin")).await
}

async fn download_whisper_from(host: &dyn Host, name: &str, url: &str) -> Result<(), String> {
    let size_mb = WHISPER_MODEL_CATALOG
        .iter()
        .find(|m| m.0 == name)
        .map(|m| m.2)
        .ok_or_else(|| format!("Unsupported model: {name}"))?;
    let token = reserve(PROVIDER_WHISPER, name).map_err(|e| e.to_string())?;

    let dir = models_dir(host);
    let dest = whisper_file(&dir, name);
    let result = async {
        // Already there and whole: nothing to fetch.
        if whisper_status_ignoring_active(&dir, name, size_mb) == SpeechModelStatus::Available {
            return Ok(());
        }
        let client = http_client()?;
        // The size is learned from the response; until then progress is measured against the
        // catalogue size, which is within a few percent.
        let mut meter = Meter::new(size_mb as u64 * 1024 * 1024, 0);
        let mut last_sent: Option<u8> = None;
        host.emit("model-download-progress", json!({ "modelName": name, "progress": 0 }));
        download_file(&client, url, &dest, size_mb as u64 * 1024 * 1024, &token, |n| {
            meter.done += n;
            if meter.due() {
                let p = meter.percent().min(99);
                set_percent(PROVIDER_WHISPER, name, p);
                if last_sent != Some(p) {
                    last_sent = Some(p);
                    host.emit("model-download-progress", json!({ "modelName": name, "progress": p }));
                }
            }
        })
        .await?;
        validate_whisper_file(&dest, size_mb).await
    }
    .await;
    release(PROVIDER_WHISPER, name);

    match result {
        Ok(()) => {
            host.emit("model-download-progress", json!({ "modelName": name, "progress": 100 }));
            host.emit("model-download-complete", json!({ "modelName": name }));
            Ok(())
        }
        Err(e) if is_cancelled(&e) => Err("CANCELLED: Download cancelled by user".to_string()),
        Err(e) => {
            host.emit("model-download-error", json!({ "modelName": name, "error": e.to_string() }));
            Err(format!("Failed to download model: {e}"))
        }
    }
}

fn whisper_status_ignoring_active(models_dir: &Path, name: &str, size_mb: u32) -> SpeechModelStatus {
    match std::fs::metadata(whisper_file(models_dir, name)) {
        Ok(meta) if meta.len() >= whisper_min_bytes(size_mb) => SpeechModelStatus::Available,
        Ok(meta) if meta.len() > 0 => SpeechModelStatus::Corrupted,
        _ => SpeechModelStatus::Missing,
    }
}

/// A complete Whisper file is big enough and starts with a ggml magic. A bad file is deleted so
/// the next attempt starts clean.
async fn validate_whisper_file(path: &Path, size_mb: u32) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let check = async {
        let meta = fs::metadata(path).await.map_err(|e| anyhow!("Invalid model file: {e}"))?;
        if meta.len() < whisper_min_bytes(size_mb) {
            return Err(anyhow!(
                "Invalid model file: {} bytes, expected at least {}",
                meta.len(),
                whisper_min_bytes(size_mb)
            ));
        }
        let mut magic = [0u8; 4];
        fs::File::open(path)
            .await
            .map_err(|e| anyhow!("Invalid model file: {e}"))?
            .read_exact(&mut magic)
            .await
            .map_err(|e| anyhow!("Invalid model file: {e}"))?;
        if &magic == b"ggml" || &magic == b"GGUF" || &magic == b"ggmf" || &magic == b"ggjt" || &magic == b"lmgg" {
            Ok(())
        } else {
            Err(anyhow!("Invalid model file: unrecognised header"))
        }
    }
    .await;
    if check.is_err() {
        let _ = fs::remove_file(path).await;
    }
    check
}

/// Downloads a Parakeet model (all of its files). Returns when every file is on disk at its
/// exact size.
pub async fn download_parakeet(host: &dyn Host, name: &str) -> Result<(), String> {
    let spec = parakeet_spec(name).ok_or_else(|| format!("Unsupported Parakeet model: {name}"))?;
    download_parakeet_from(host, spec.name, spec.base_url, spec.artifacts).await
}

async fn download_parakeet_from(
    host: &dyn Host,
    name: &str,
    base_url: &str,
    artifacts: &'static [Artifact],
) -> Result<(), String> {
    let token = reserve(PROVIDER_PARAKEET, name).map_err(|e| e.to_string())?;
    let dir = parakeet_dir(&models_dir(host), name);

    let result = async {
        let client = http_client()?;
        let total: u64 = artifacts.iter().map(|a| a.exact_bytes).sum();
        let mut meter = Meter::new(total, 0);
        let emit = |meter: &Meter, in_flight: bool| {
            let mut percent = meter.percent();
            if in_flight {
                percent = percent.min(99);
            }
            set_percent(PROVIDER_PARAKEET, name, percent);
            host.emit(
                "parakeet-model-download-progress",
                json!({
                    "modelName": name,
                    "progress": percent,
                    "downloaded_bytes": meter.done,
                    "total_bytes": meter.total,
                    "downloaded_mb": meter.done as f64 / (1024.0 * 1024.0),
                    "total_mb": meter.total as f64 / (1024.0 * 1024.0),
                    "speed_mbps": meter.speed_mbps(),
                    "status": if in_flight { "downloading" } else { "completed" }
                }),
            );
        };
        emit(&meter, true);

        for artifact in artifacts {
            let dest = dir.join(artifact.filename);
            // A file that is already whole counts in full and is not fetched again.
            if fs::metadata(&dest).await.map(|m| m.len() == artifact.exact_bytes).unwrap_or(false) {
                meter.done += artifact.exact_bytes;
                continue;
            }
            let _ = fs::remove_file(&dest).await;
            let url = format!("{base_url}/{}", artifact.filename);
            download_file(&client, &url, &dest, artifact.exact_bytes, &token, |n| {
                meter.done += n;
                if meter.due() {
                    emit(&meter, true);
                }
            })
            .await?;
            let size = fs::metadata(&dest).await.map(|m| m.len()).unwrap_or(0);
            if size != artifact.exact_bytes {
                let _ = fs::remove_file(&dest).await;
                return Err(anyhow!(
                    "Invalid download: {} has {} bytes, expected exactly {} bytes",
                    artifact.filename,
                    size,
                    artifact.exact_bytes
                ));
            }
        }
        meter.done = meter.total;
        emit(&meter, false);
        Ok(())
    }
    .await;
    release(PROVIDER_PARAKEET, name);

    match result {
        Ok(()) => {
            host.emit("parakeet-model-download-complete", json!({ "modelName": name }));
            Ok(())
        }
        Err(e) if is_cancelled(&e) => {
            host.emit(
                "parakeet-model-download-progress",
                json!({ "modelName": name, "progress": 0, "status": "cancelled" }),
            );
            Err("CANCELLED: Download cancelled by user".to_string())
        }
        Err(e) => {
            host.emit("parakeet-model-download-error", json!({ "modelName": name, "error": e.to_string() }));
            Err(format!("Failed to download Parakeet model: {e}"))
        }
    }
}

/// Downloads any catalogued model.
pub async fn download_model(host: &dyn Host, provider: &str, name: &str) -> Result<(), String> {
    match provider {
        PROVIDER_WHISPER => download_whisper(host, name).await,
        PROVIDER_PARAKEET => download_parakeet(host, name).await,
        other => Err(format!("Unknown speech provider: {other}")),
    }
}

/// Retry after a failure: a model left corrupted is deleted first, a clean partial download
/// resumes.
pub async fn retry_download(host: &dyn Host, provider: &str, name: &str) -> Result<(), String> {
    let dir = models_dir(host);
    if matches!(model_status(&dir, provider, name), Ok(SpeechModelStatus::Corrupted)) {
        delete_model(&dir, provider, name).await.map_err(|e| e.to_string())?;
    }
    download_model(host, provider, name).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct TestHost {
        dir: PathBuf,
        events: StdMutex<Vec<(String, serde_json::Value)>>,
    }

    impl TestHost {
        fn new(dir: &Path) -> Arc<Self> {
            Arc::new(TestHost { dir: dir.to_path_buf(), events: StdMutex::new(Vec::new()) })
        }
        fn names(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|e| e.0.clone()).collect()
        }
    }

    impl Host for TestHost {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }
        fn app_data_dir(&self) -> PathBuf {
            self.dir.clone()
        }
    }

    /// Serves `body` for every request, honouring `Range: bytes=N-` with a 206.
    async fn serve(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { return };
                let body = body.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).to_string();
                    let start = request
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("range: bytes=").map(str::to_string))
                        .and_then(|r| r.trim_end_matches('-').trim().parse::<usize>().ok());
                    let (status, slice) = match start {
                        Some(s) if s <= body.len() => ("206 Partial Content", &body[s..]),
                        _ => ("200 OK", &body[..]),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(slice).await;
                });
            }
        });
        format!("http://{addr}")
    }

    /// A download registers its model in the process-wide `registry()`, and `whisper_status` reports a
    /// registered model as downloading whatever is on disk. Every test that downloads a Whisper
    /// model, or lists models that another test downloads, holds this.
    fn tiny_model_lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A file just over the completeness threshold of a catalogue model of `size_mb`.
    fn whole_whisper_body(size_mb: u32) -> Vec<u8> {
        let mut body = b"ggml".to_vec();
        body.resize(whisper_min_bytes(size_mb) as usize + 16, 0);
        body
    }

    #[test]
    fn missing_models_are_reported_missing() {
        // Lists every catalogue model, `tiny-q5_1` included, so it must not run while a download test has that
        // model registered ("downloading" is reported whatever is on disk).
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        let models = list_whisper_models(dir.path());
        assert!(models.len() >= 12);
        assert!(models.iter().all(|m| m.status == SpeechModelStatus::Missing));
        let parakeet = list_parakeet_models(dir.path());
        assert_eq!(parakeet.len(), 2);
        assert!(!has_available_parakeet_model(dir.path()));
    }

    #[test]
    fn a_short_whisper_file_is_corrupted_and_a_whole_one_available() {
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(whisper_file(dir.path(), "tiny-q5_1"), b"ggml").unwrap();
        assert_eq!(
            model_status(dir.path(), PROVIDER_WHISPER, "tiny-q5_1").unwrap(),
            SpeechModelStatus::Corrupted
        );
        std::fs::write(whisper_file(dir.path(), "tiny-q5_1"), whole_whisper_body(31)).unwrap();
        assert!(is_model_available(dir.path(), PROVIDER_WHISPER, "tiny-q5_1"));
    }

    #[test]
    fn parakeet_needs_every_file_at_its_exact_size() {
        let dir = tempfile::tempdir().unwrap();
        let spec = &PARAKEET_SPECS[0];
        let model_dir = parakeet_dir(dir.path(), spec.name);
        std::fs::create_dir_all(&model_dir).unwrap();
        std::fs::write(model_dir.join(spec.artifacts[0].filename), b"short").unwrap();
        assert_eq!(
            model_status(dir.path(), PROVIDER_PARAKEET, spec.name).unwrap(),
            SpeechModelStatus::Corrupted
        );
    }

    #[test]
    fn unknown_models_and_providers_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert!(model_status(dir.path(), PROVIDER_WHISPER, "nope").is_err());
        assert!(model_status(dir.path(), "deepgram", "x").is_err());
    }

    #[tokio::test]
    async fn whisper_download_writes_file_and_emits_events() {
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        let base = serve(whole_whisper_body(31)).await;
        download_whisper_from(host.as_ref(), "tiny-q5_1", &format!("{base}/x.bin")).await.unwrap();
        assert!(is_model_available(&models_dir(host.as_ref()), PROVIDER_WHISPER, "tiny-q5_1"));
        assert!(!part_path(&whisper_file(&models_dir(host.as_ref()), "tiny-q5_1")).exists());
        let names = host.names();
        assert_eq!(names.first().map(String::as_str), Some("model-download-progress"));
        assert_eq!(names.last().map(String::as_str), Some("model-download-complete"));
        assert!(!is_downloading(PROVIDER_WHISPER, "tiny-q5_1"));
    }

    #[tokio::test]
    async fn a_partial_download_resumes() {
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        let body = whole_whisper_body(57);
        let base = serve(body.clone()).await;
        let models = models_dir(host.as_ref());
        std::fs::create_dir_all(&models).unwrap();
        let dest = whisper_file(&models, "base-q5_1");
        std::fs::write(part_path(&dest), &body[..1000]).unwrap();
        download_whisper_from(host.as_ref(), "base-q5_1", &format!("{base}/x.bin")).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), body);
    }

    #[tokio::test]
    async fn a_file_with_a_bad_header_is_rejected_and_removed() {
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        let mut body = whole_whisper_body(74);
        body[0] = b'X';
        let base = serve(body).await;
        let err = download_whisper_from(host.as_ref(), "tiny", &format!("{base}/x.bin")).await.unwrap_err();
        assert!(err.contains("Invalid model file"), "{err}");
        assert!(!whisper_file(&models_dir(host.as_ref()), "tiny").exists());
        assert!(host.names().contains(&"model-download-error".to_string()));
    }

    #[tokio::test]
    async fn parakeet_download_checks_exact_sizes_and_reports_bytes() {
        static ARTIFACTS: &[Artifact] = &[Artifact { filename: "a.bin", exact_bytes: 64 }];
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        let base = serve(vec![7u8; 64]).await;
        download_parakeet_from(host.as_ref(), "test-model", &base, ARTIFACTS).await.unwrap();
        assert_eq!(std::fs::metadata(parakeet_dir(&models_dir(host.as_ref()), "test-model").join("a.bin")).unwrap().len(), 64);
        let events = host.events.lock().unwrap();
        let last_progress = events.iter().rev().find(|e| e.0 == "parakeet-model-download-progress").unwrap();
        assert_eq!(last_progress.1["status"], "completed");
        assert_eq!(last_progress.1["progress"], 100);
        assert_eq!(events.last().unwrap().0, "parakeet-model-download-complete");
    }

    #[tokio::test]
    async fn parakeet_wrong_size_fails_without_leaving_the_file() {
        static ARTIFACTS: &[Artifact] = &[Artifact { filename: "b.bin", exact_bytes: 64 }];
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        let base = serve(vec![7u8; 10]).await;
        let err = download_parakeet_from(host.as_ref(), "test-model-2", &base, ARTIFACTS).await.unwrap_err();
        assert!(err.contains("expected exactly 64"), "{err}");
        assert!(!parakeet_dir(&models_dir(host.as_ref()), "test-model-2").join("b.bin").exists());
    }

    #[tokio::test]
    async fn cancelling_keeps_the_partial_file_and_announces_it_for_parakeet() {
        static ARTIFACTS: &[Artifact] = &[Artifact { filename: "c.bin", exact_bytes: 64 }];
        let dir = tempfile::tempdir().unwrap();
        let host = TestHost::new(dir.path());
        // A server that never answers keeps the download pending until cancelled.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _held = listener.accept().await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let h = host.clone();
        let task = tokio::spawn(async move {
            download_parakeet_from(h.as_ref(), "test-model-3", &format!("http://{addr}"), ARTIFACTS).await
        });
        for _ in 0..50 {
            if is_downloading(PROVIDER_PARAKEET, "test-model-3") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(cancel_download(PROVIDER_PARAKEET, "test-model-3"));
        let err = task.await.unwrap().unwrap_err();
        assert!(err.starts_with("CANCELLED"));
        assert!(!is_downloading(PROVIDER_PARAKEET, "test-model-3"));
        let events = host.events.lock().unwrap();
        assert_eq!(events.last().unwrap().1["status"], "cancelled");
    }

    #[tokio::test]
    async fn a_second_download_of_the_same_model_is_refused() {
        let _held = reserve(PROVIDER_WHISPER, "dup-test").unwrap();
        assert!(reserve(PROVIDER_WHISPER, "dup-test").is_err());
        release(PROVIDER_WHISPER, "dup-test");
    }

    #[tokio::test]
    async fn delete_removes_files_and_tolerates_missing() {
        let _lock = tiny_model_lock();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(whisper_file(dir.path(), "tiny-q5_1"), b"ggml").unwrap();
        delete_model(dir.path(), PROVIDER_WHISPER, "tiny-q5_1").await.unwrap();
        assert!(!whisper_file(dir.path(), "tiny-q5_1").exists());
        delete_model(dir.path(), PROVIDER_WHISPER, "tiny-q5_1").await.unwrap();
        assert!(delete_model(dir.path(), PROVIDER_WHISPER, "nope").await.is_err());
    }
}
