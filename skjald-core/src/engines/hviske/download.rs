//! Downloading hviske for a design partner.
//!
//! hviske's weights are CC BY-NC 4.0 and cleared for the design partners only, so they are not on a public
//! mirror (`crate::mirror`): the Skjald Cloud service gives them to a signed-in account on its allow list
//! (`cloud/src/routes/models.ts`). This asks for the manifest, then for each file, resuming a stopped download
//! from its `.part` file, and checks every file's SHA-256 before it is moved into place. A file that is already
//! whole (the right size; it was checked when it arrived) is not fetched again.
//!
//! Always built: it needs no ONNX Runtime, only the cloud account the app already has.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

use super::{model_dir, status, DEFAULT_HVISKE_MODEL, REQUIRED_FILES};
use crate::cloud::account::get_authed;
use crate::cloud::processing::CloudError;
use crate::host::Host;
use crate::onboarding::speech::models_dir;

/// Why a download did not complete. `code` is what the app switches on; `message` is for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadError {
    /// Not signed in to Skjald Cloud (or the service refused the session).
    SignIn,
    /// Signed in, but not on the design-partner list. Carries the service's own sentence.
    NotAllowed(String),
    /// This service does not offer the model.
    NotOffered,
    Failed(String),
    Cancelled,
}

impl DownloadError {
    pub fn code(&self) -> &'static str {
        match self {
            DownloadError::SignIn => "sign_in",
            DownloadError::NotAllowed(_) => "not_allowed",
            DownloadError::NotOffered => "not_offered",
            DownloadError::Failed(_) => "failed",
            DownloadError::Cancelled => "cancelled",
        }
    }

    pub fn message(&self) -> String {
        match self {
            DownloadError::SignIn => "Sign in to Skjald Cloud to download the Danish model.".to_string(),
            DownloadError::NotAllowed(m) => m.clone(),
            DownloadError::NotOffered => "The Danish model is not offered by this service.".to_string(),
            DownloadError::Failed(m) => m.clone(),
            DownloadError::Cancelled => "Cancelled".to_string(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct Manifest {
    model: String,
    files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, Deserialize)]
struct ManifestFile {
    name: String,
    bytes: u64,
    sha256: String,
}

/// How long the stream may go quiet before the download is called stalled (it resumes next time).
const STALL: Duration = Duration::from_secs(60);

static RUNNING: AtomicBool = AtomicBool::new(false);

struct Running;
impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

/// True while a hviske download is in progress in this process.
pub fn is_downloading() -> bool {
    RUNNING.load(Ordering::SeqCst)
}

fn failed(m: impl Into<String>) -> DownloadError {
    DownloadError::Failed(m.into())
}

fn cloud_error(e: CloudError) -> DownloadError {
    match e {
        CloudError::NotSignedIn | CloudError::SignInRequired => DownloadError::SignIn,
        CloudError::NotAvailable => failed("Skjald Cloud is not set up in this build, so the Danish model cannot be downloaded."),
        other => failed(other.to_string()),
    }
}

/// Turns a non-success answer into the error the person should see.
async fn refused(res: reqwest::Response) -> DownloadError {
    let status = res.status().as_u16();
    let body: serde_json::Value = res.json().await.unwrap_or_default();
    let code = body["code"].as_str().unwrap_or("");
    let message = body["error"].as_str().unwrap_or("").to_string();
    match (status, code) {
        (401, _) | (403, "account_required") => DownloadError::SignIn,
        (403, _) => DownloadError::NotAllowed(if message.is_empty() { "The Danish model is only available to design partners.".into() } else { message }),
        (404, _) => DownloadError::NotOffered,
        (503, _) => failed("The Danish model is not ready on the server yet. Try again later."),
        (s, _) => failed(format!("The service answered {s} when asked for the Danish model.")),
    }
}

async fn fetch_manifest(pool: &SqlitePool) -> Result<Manifest, DownloadError> {
    let res = get_authed(pool, "/v1/models/hviske", None).await.map_err(cloud_error)?;
    if !res.status().is_success() {
        return Err(refused(res).await);
    }
    let manifest: Manifest = res.json().await.map_err(|_| failed("The service sent a model list this version does not understand."))?;
    if manifest.model != DEFAULT_HVISKE_MODEL {
        return Err(failed(format!("The service offers {}, which this version does not use.", manifest.model)));
    }
    // Every file the engine needs, by a plain name (the name becomes a path on this device).
    for required in REQUIRED_FILES {
        let Some(f) = manifest.files.iter().find(|f| f.name == *required) else {
            return Err(failed(format!("The service's model list lacks {required}.")));
        };
        if f.bytes == 0 || f.sha256.len() != 64 {
            return Err(failed(format!("The service's model list is wrong for {required}.")));
        }
    }
    Ok(manifest)
}

async fn size_of(path: &Path) -> Option<u64> {
    fs::metadata(path).await.ok().map(|m| m.len())
}

async fn sha256_of(path: &Path) -> Result<String, DownloadError> {
    let mut file = fs::File::open(path).await.map_err(|e| failed(format!("Could not read {}: {e}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).await.map_err(|e| failed(format!("Could not read {}: {e}", path.display())))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Downloads the model into `<models>/hviske/<model>/`. Safe to call again after a stop: finished files are kept
/// and a half-finished one continues. Emits `model-download-progress` (`{modelName, provider: "hviske", progress}`),
/// then `hviske-model-download-complete` or `hviske-model-download-error`.
pub async fn download(host: &dyn Host, pool: &SqlitePool, cancel: &CancellationToken) -> Result<(), DownloadError> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err(failed("The Danish model is already downloading."));
    }
    let _running = Running;
    let result = run(host, pool, cancel).await;
    match &result {
        Ok(()) => host.emit("hviske-model-download-complete", json!({ "modelName": DEFAULT_HVISKE_MODEL })),
        Err(DownloadError::Cancelled) => {}
        Err(e) => host.emit("hviske-model-download-error", json!({ "modelName": DEFAULT_HVISKE_MODEL, "error": e.message(), "code": e.code() })),
    }
    result
}

async fn run(host: &dyn Host, pool: &SqlitePool, cancel: &CancellationToken) -> Result<(), DownloadError> {
    let manifest = fetch_manifest(pool).await?;
    let models = models_dir(host);
    let dir = model_dir(&models, &manifest.model);
    fs::create_dir_all(&dir).await.map_err(|e| failed(format!("Could not create the model folder: {e}")))?;

    let wanted: Vec<&ManifestFile> = REQUIRED_FILES.iter().filter_map(|n| manifest.files.iter().find(|f| f.name == *n)).collect();
    let total: u64 = wanted.iter().map(|f| f.bytes).sum();
    let mut done: u64 = 0;
    let mut last_percent: i64 = -1;
    let mut progress = |done: u64, host: &dyn Host| {
        let p = ((done as f64 / total as f64) * 100.0).floor().min(99.0) as i64;
        if p != last_percent {
            last_percent = p;
            host.emit("model-download-progress", json!({ "modelName": manifest.model, "provider": "hviske", "progress": p }));
        }
    };
    progress(0, host);

    for f in wanted {
        let dest = dir.join(&f.name);
        let part = dir.join(format!("{}.part", f.name));
        if size_of(&dest).await == Some(f.bytes) {
            done += f.bytes;
            progress(done, host);
            continue;
        }
        let _ = fs::remove_file(&dest).await; // a file of the wrong size is not a start for anything

        let mut have = size_of(&part).await.unwrap_or(0);
        if have > f.bytes {
            let _ = fs::remove_file(&part).await;
            have = 0;
        }
        if have < f.bytes {
            let res = get_authed(pool, &format!("/v1/models/hviske/files/{}", f.name), Some(have)).await.map_err(cloud_error)?;
            if !res.status().is_success() {
                return Err(refused(res).await);
            }
            // Asked to resume but answered 200: the server sent the whole file, so start again from zero.
            let resumed = res.status().as_u16() == 206;
            if have > 0 && !resumed {
                have = 0;
            }
            let mut out = if have > 0 {
                fs::OpenOptions::new().append(true).open(&part).await
            } else {
                fs::File::create(&part).await
            }
            .map_err(|e| failed(format!("Could not write {}: {e}", part.display())))?;
            done += have;
            progress(done, host);

            let mut stream = res.bytes_stream();
            loop {
                let next = tokio::select! {
                    _ = cancel.cancelled() => return Err(DownloadError::Cancelled),
                    next = tokio::time::timeout(STALL, stream.next()) => next,
                };
                let chunk = match next {
                    Err(_) => return Err(failed("The download stalled. Try again; it continues where it stopped.")),
                    Ok(None) => break,
                    Ok(Some(Err(e))) => return Err(failed(format!("The download was interrupted: {e}. Try again; it continues where it stopped."))),
                    Ok(Some(Ok(chunk))) => chunk,
                };
                out.write_all(&chunk).await.map_err(|e| failed(format!("Could not write {}: {e}", part.display())))?;
                done += chunk.len() as u64;
                progress(done, host);
            }
            out.flush().await.map_err(|e| failed(format!("Could not write {}: {e}", part.display())))?;
            drop(out);
        } else {
            done += f.bytes;
        }

        if size_of(&part).await != Some(f.bytes) {
            return Err(failed("The connection closed before the whole file arrived. Try again; it continues where it stopped."));
        }
        if sha256_of(&part).await? != f.sha256.to_ascii_lowercase() {
            let _ = fs::remove_file(&part).await;
            return Err(failed(format!("{} arrived damaged. Try again.", f.name)));
        }
        fs::rename(&part, &dest).await.map_err(|e| failed(format!("Could not save {}: {e}", f.name)))?;
    }

    if !status(&models, &manifest.model).installed {
        return Err(failed("The model is still incomplete after the download."));
    }
    host.emit("model-download-progress", json!({ "modelName": manifest.model, "provider": "hviske", "progress": 100 }));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use axum::{
        extract::{Path as AxPath, State},
        http::{HeaderMap, StatusCode},
        response::IntoResponse,
        routing::get,
        Json, Router,
    };
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    struct TestHost {
        dir: PathBuf,
        events: Mutex<Vec<(String, serde_json::Value)>>,
    }
    impl Host for TestHost {
        fn emit(&self, event: &str, payload: serde_json::Value) {
            self.events.lock().unwrap().push((event.to_string(), payload));
        }
        fn app_data_dir(&self) -> PathBuf {
            self.dir.clone()
        }
    }
    impl TestHost {
        fn new(dir: &Path) -> Arc<Self> {
            Arc::new(TestHost { dir: dir.to_path_buf(), events: Mutex::new(Vec::new()) })
        }
        fn names(&self) -> Vec<String> {
            self.events.lock().unwrap().iter().map(|e| e.0.clone()).collect()
        }
    }

    #[derive(Clone)]
    struct Svc {
        files: Arc<HashMap<String, Vec<u8>>>,
        /// The sha the manifest claims, per file (tests make one wrong).
        shas: Arc<HashMap<String, String>>,
        gate: Arc<Mutex<(u16, &'static str)>>, // status and code to answer the manifest with when not 200
        ranges: Arc<Mutex<Vec<String>>>,
        ignore_range: bool,
    }

    fn sha(b: &[u8]) -> String {
        hex::encode(Sha256::digest(b))
    }

    fn sample_files() -> HashMap<String, Vec<u8>> {
        REQUIRED_FILES.iter().enumerate().map(|(i, n)| (n.to_string(), vec![i as u8 + 1; 40_000 + i * 1000])).collect()
    }

    async fn serve(svc: Svc) -> String {
        async fn manifest(State(s): State<Svc>, h: HeaderMap) -> impl IntoResponse {
            if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer beta-key") {
                return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({"error":"no"}))).into_response();
            }
            let (code, tag) = *s.gate.lock().unwrap();
            if code != 200 {
                return (StatusCode::from_u16(code).unwrap(), Json(serde_json::json!({"error":"Only design partners.","code":tag}))).into_response();
            }
            let files: Vec<_> = REQUIRED_FILES
                .iter()
                .map(|n| serde_json::json!({"name": n, "bytes": s.files[*n].len(), "sha256": s.shas[*n]}))
                .collect();
            Json(serde_json::json!({"model": DEFAULT_HVISKE_MODEL, "files": files})).into_response()
        }
        async fn file(State(s): State<Svc>, AxPath(name): AxPath<String>, h: HeaderMap) -> impl IntoResponse {
            let Some(body) = s.files.get(&name) else { return StatusCode::NOT_FOUND.into_response() };
            let range = h.get("range").and_then(|v| v.to_str().ok()).map(str::to_string);
            if let Some(r) = &range {
                s.ranges.lock().unwrap().push(format!("{name} {r}"));
            }
            let start = range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.trim_end_matches('-').parse::<usize>().ok());
            match start {
                Some(from) if !s.ignore_range => {
                    let mut hm = HeaderMap::new();
                    hm.insert("content-range", format!("bytes {from}-{}/{}", body.len() - 1, body.len()).parse().unwrap());
                    (StatusCode::PARTIAL_CONTENT, hm, body[from..].to_vec()).into_response()
                }
                _ => (StatusCode::OK, body.clone()).into_response(),
            }
        }
        let app = Router::new().route("/v1/models/hviske", get(manifest)).route("/v1/models/hviske/files/:name", get(file)).with_state(svc);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn svc() -> Svc {
        let files = sample_files();
        let shas = files.iter().map(|(n, b)| (n.clone(), sha(b))).collect();
        Svc { files: Arc::new(files), shas: Arc::new(shas), gate: Arc::new(Mutex::new((200, ""))), ranges: Arc::new(Mutex::new(vec![])), ignore_range: false }
    }

    async fn signed_in(url: &str) -> SqlitePool {
        let pool = test_pool().await;
        crate::cloud::account::store_static_key(&pool, url, "beta-key").await.unwrap();
        pool
    }

    // The download is a process-wide singleton, so these tests run one at a time.
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn downloads_every_file_checks_it_and_reports_progress() {
        let _g = ONE_AT_A_TIME.lock().await;
        let s = svc();
        let url = serve(s.clone()).await;
        let pool = signed_in(&url).await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());

        download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap();

        let dir = model_dir(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL);
        for (name, body) in s.files.iter() {
            assert_eq!(&std::fs::read(dir.join(name)).unwrap(), body, "{name}");
            assert!(!dir.join(format!("{name}.part")).exists(), "{name} part file is gone");
        }
        assert!(status(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL).installed);
        let names = host.names();
        assert!(names.contains(&"model-download-progress".to_string()));
        assert_eq!(names.last().map(String::as_str), Some("hviske-model-download-complete"));
        let last_progress = host.events.lock().unwrap().iter().rev().find(|e| e.0 == "model-download-progress").unwrap().1["progress"].as_i64();
        assert_eq!(last_progress, Some(100));
        assert!(!is_downloading());
    }

    #[tokio::test]
    async fn a_stopped_download_resumes_and_a_finished_file_is_not_fetched_again() {
        let _g = ONE_AT_A_TIME.lock().await;
        let s = svc();
        let url = serve(s.clone()).await;
        let pool = signed_in(&url).await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());
        let dir = model_dir(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL);
        std::fs::create_dir_all(&dir).unwrap();
        // One file whole already, one half there.
        std::fs::write(dir.join(REQUIRED_FILES[0]), &s.files[REQUIRED_FILES[0]]).unwrap();
        let half = &s.files[REQUIRED_FILES[1]][..10_000];
        std::fs::write(dir.join(format!("{}.part", REQUIRED_FILES[1])), half).unwrap();

        download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap();

        let ranges = s.ranges.lock().unwrap().clone();
        assert_eq!(ranges, vec![format!("{} bytes=10000-", REQUIRED_FILES[1])], "only the half file asked, from where it stopped");
        assert_eq!(std::fs::read(dir.join(REQUIRED_FILES[1])).unwrap(), s.files[REQUIRED_FILES[1]]);
    }

    #[tokio::test]
    async fn a_server_that_ignores_the_range_starts_that_file_over() {
        let _g = ONE_AT_A_TIME.lock().await;
        let mut s = svc();
        s.ignore_range = true;
        let url = serve(s.clone()).await;
        let pool = signed_in(&url).await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());
        let dir = model_dir(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.part", REQUIRED_FILES[2])), &s.files[REQUIRED_FILES[2]][..5_000]).unwrap();

        download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap();
        assert_eq!(std::fs::read(dir.join(REQUIRED_FILES[2])).unwrap(), s.files[REQUIRED_FILES[2]]);
    }

    #[tokio::test]
    async fn a_file_with_the_wrong_hash_is_thrown_away_not_installed() {
        let _g = ONE_AT_A_TIME.lock().await;
        let mut s = svc();
        let bad = REQUIRED_FILES[3].to_string();
        let mut shas = (*s.shas).clone();
        shas.insert(bad.clone(), sha(b"something else"));
        s.shas = Arc::new(shas);
        let url = serve(s.clone()).await;
        let pool = signed_in(&url).await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());

        let err = download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap_err();
        assert!(matches!(&err, DownloadError::Failed(m) if m.contains(&bad) && m.contains("damaged")), "{err:?}");
        let dir = model_dir(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL);
        assert!(!dir.join(&bad).exists() && !dir.join(format!("{bad}.part")).exists());
        assert!(!status(&models_dir(host.as_ref()), DEFAULT_HVISKE_MODEL).installed);
        assert!(host.names().contains(&"hviske-model-download-error".to_string()));
    }

    #[tokio::test]
    async fn says_why_when_the_service_refuses() {
        let _g = ONE_AT_A_TIME.lock().await;
        for (status_code, tag, want) in [(403u16, "not_allowed", "not_allowed"), (403, "account_required", "sign_in"), (404, "not_offered", "not_offered"), (503, "unavailable", "failed")] {
            let s = svc();
            *s.gate.lock().unwrap() = (status_code, tag);
            let url = serve(s).await;
            let pool = signed_in(&url).await;
            let tmp = tempfile::tempdir().unwrap();
            let host = TestHost::new(tmp.path());
            let err = download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap_err();
            assert_eq!(err.code(), want, "{status_code} {tag}");
            if want == "not_allowed" {
                assert_eq!(err.message(), "Only design partners.", "the service's own sentence reaches the person");
            }
        }
    }

    #[tokio::test]
    async fn needs_a_stored_sign_in_and_a_service() {
        let _g = ONE_AT_A_TIME.lock().await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());
        // No stored token. A build with no address compiled in cannot reach a service at all ("failed"); the usual build
        // talks to production by default, so it asks the person to sign in.
        let pool = test_pool().await;
        let err = download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap_err();
        let want = if crate::cloud::account::DEFAULT_SERVICE_URL.is_empty() { "failed" } else { "sign_in" };
        assert_eq!(err.code(), want, "{err:?}");
        // A service but a wrong token: the service answers 401.
        let url = serve(svc()).await;
        let pool = test_pool().await;
        crate::cloud::account::store_static_key(&pool, &url, "wrong").await.unwrap();
        let err = download(host.as_ref(), &pool, &CancellationToken::new()).await.unwrap_err();
        assert_eq!(err.code(), "sign_in", "{err:?}");
    }

    #[tokio::test]
    async fn cancelling_stops_it_and_keeps_what_arrived() {
        let _g = ONE_AT_A_TIME.lock().await;
        let s = svc();
        let url = serve(s).await;
        let pool = signed_in(&url).await;
        let tmp = tempfile::tempdir().unwrap();
        let host = TestHost::new(tmp.path());
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = download(host.as_ref(), &pool, &cancel).await.unwrap_err();
        assert_eq!(err, DownloadError::Cancelled);
        assert!(!host.names().contains(&"hviske-model-download-error".to_string()), "a cancel is not an error");
        assert!(!is_downloading());
    }
}
