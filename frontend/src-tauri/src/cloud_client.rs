//! The HTTP client for Skjald Cloud (`cloud/` in this repo): the [`CloudProcessor`] that
//! `cloud_processing` was waiting for. It is only built by `cloud_run::processor_if_cloud`,
//! which needs Cloud chosen *and* a stored service URL and token, so no audio can leave the
//! device through this code otherwise.
//!
//! The wire contract is `cloud/docs/contract-v3.md` (and `cloud/README.md` for jobs); change them
//! together. Accounts (sign-in, session, entitlement, `/v1/me`) are in `cloud_account`. Every
//! request carries `X-Skjald-Client` ([`client_header`]).
//!
//! The upload itself goes through [`UploadTransport`]: [`ReqwestTransport`] streams the file from
//! the app process, which is right on the Mac. iOS suspends the app mid-upload, so there the
//! processor is built with `cloud_upload_ios::transport()` (a background `URLSession`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::{multipart, Body, Client, RequestBuilder, Response, StatusCode};
use tokio_util::io::ReaderStream;

use crate::cloud_processing::{
    CloudError, CloudProcessor, JobHandle, JobRequest, JobResult, JobState, JobStatus,
};

/// A well-formed id no job has, used only to test the token.
const AUTH_PROBE_ID: &str = "00000000-0000-4000-8000-000000000000";

/// How long a run keeps polling through status errors (no connection, a suspended app that has
/// just resumed, a service restart) before it gives the job up. Wall clock, not a count: a
/// phone that was asleep for twenty minutes must not burn a retry per missed poll.
pub const STATUS_RETRY_BUDGET: Duration = Duration::from_secs(15 * 60);

/// Uploads one recording and starts its job. `on_progress(sent, total)` is in bytes.
///
/// The implementation must send `metadata` first and `audio` second, with a `Content-Length`
/// (contract-v2: the service rejects on the headers before reading the audio, and the iOS
/// background uploader builds the multipart body as a file).
#[async_trait]
pub trait UploadTransport: Send + Sync {
    async fn upload(
        &self,
        base_url: &str,
        token: &str,
        audio_path: &Path,
        request: &JobRequest,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<JobHandle, CloudError>;
}

/// Told when the service refuses the token the processor was built with (401). For a session
/// token `cloud_account` clears it, so the person is signed out and the UI asks to sign in; there
/// is no silent re-registration any more.
#[async_trait]
pub trait SessionGuard: Send + Sync {
    async fn token_refused(&self);
}

/// The `X-Skjald-Client` header name.
pub const CLIENT_HEADER: &str = "X-Skjald-Client";

/// `ios/<version>` or `macos/<version>`: what the service uses to demand an update (426). The
/// iPhone background uploader gets this value as a parameter and sets the header itself.
pub fn client_header() -> String {
    format!("{}/{}", crate::cloud_account::platform_name().unwrap_or("desktop"), env!("CARGO_PKG_VERSION"))
}

/// A client whose every request carries [`client_header`].
pub(crate) fn client_builder() -> reqwest::ClientBuilder {
    let mut headers = reqwest::header::HeaderMap::new();
    if let Ok(v) = reqwest::header::HeaderValue::from_str(&client_header()) {
        headers.insert(CLIENT_HEADER, v);
    }
    Client::builder().default_headers(headers)
}

pub struct HttpCloudProcessor {
    base_url: String,
    token: Mutex<String>,
    client: Client,
    transport: Arc<dyn UploadTransport>,
    guard: Option<Arc<dyn SessionGuard>>,
    /// A beta key: no account, no quota, so the pre-upload allowance check is skipped.
    static_key: bool,
}

fn build_client() -> Client {
    // No overall timeout: an upload of a long meeting on a slow link is legitimately
    // slow. Only connecting is bounded.
    client_builder().connect_timeout(Duration::from_secs(15)).build().expect("reqwest client")
}

impl HttpCloudProcessor {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Self {
        Self::with_transport(base_url, token, Arc::new(ReqwestTransport::new()))
    }

    pub fn with_transport(base_url: impl Into<String>, token: impl Into<String>, transport: Arc<dyn UploadTransport>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            token: Mutex::new(token.into()),
            client: build_client(),
            transport,
            guard: None,
            static_key: false,
        }
    }

    pub fn with_session_guard(mut self, guard: Arc<dyn SessionGuard>) -> Self {
        self.guard = Some(guard);
        self
    }

    /// The token is a beta key (no account, no quota).
    pub fn with_static_key(mut self, is_static: bool) -> Self {
        self.static_key = is_static;
        self
    }

    /// [`fail`], and a 401 also tells the guard so a refused session token is forgotten.
    async fn fail(&self, res: Response) -> CloudError {
        let refused = res.status() == StatusCode::UNAUTHORIZED;
        let err = fail(res).await;
        if refused {
            if let Some(g) = &self.guard {
                g.token_refused().await;
            }
        }
        err
    }

    fn token(&self) -> String {
        self.token.lock().unwrap().clone()
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn authed(&self, rb: RequestBuilder) -> RequestBuilder {
        rb.bearer_auth(self.token())
    }

    /// Check the token before streaming any audio. A server that rejects an upload without
    /// reading it closes the connection mid-body, which reads as "could not reach the
    /// service" instead of "sign in", after the person has waited through the upload.
    /// Any answer but 401 (here a 404: the id is a made-up one) means the token is good. A 401
    /// means the session is over: it is forgotten (the guard) and the person must sign in again.
    async fn check_token(&self) -> Result<(), CloudError> {
        let res = self.authed(self.client.get(self.url(&format!("/v1/jobs/{AUTH_PROBE_ID}")))).send().await.map_err(network)?;
        match res.status() {
            StatusCode::UNAUTHORIZED => Err(self.fail(res).await),
            StatusCode::UPGRADE_REQUIRED => Err(fail(res).await),
            _ => Ok(()),
        }
    }

    /// Best effort, before any audio is sent: a service that refuses an upload on its headers
    /// (402) may close the connection while the body is still going out, which the client sees as
    /// a broken pipe rather than the 402. `/v1/me` says the same thing without that race. Refuses
    /// only when the account has no plan and the trial's words are gone (`NoPlan`), or the plan's
    /// words for the period are gone (`QuotaExceeded`). Everything else, and any failure of the
    /// check itself (offline, a 403 for a key), lets the upload decide. Static keys skip it.
    async fn check_allowance(&self) -> Result<(), CloudError> {
        if self.static_key {
            return Ok(());
        }
        let Ok(res) = self.authed(self.client.get(self.url("/v1/me"))).timeout(Duration::from_secs(10)).send().await else { return Ok(()) };
        if !res.status().is_success() {
            return Ok(());
        }
        let Ok(me) = res.json::<serde_json::Value>().await else { return Ok(()) };
        let num = |p: &str| me.pointer(p).and_then(serde_json::Value::as_f64);
        let has_tier = me.get("tier").map_or(false, |t| !t.is_null());
        if !has_tier {
            return match num("/trial/wordsLeft") {
                Some(left) if left <= 0.0 => Err(CloudError::NoPlan),
                _ => Ok(()),
            };
        }
        match (num("/usage/words"), num("/usage/limitWords")) {
            (Some(used), Some(limit)) if used >= limit => Err(CloudError::QuotaExceeded),
            _ => Ok(()),
        }
    }

    /// [`CloudProcessor::submit`] with byte progress for the upload.
    pub async fn submit_with_progress(
        &self,
        audio_path: &Path,
        request: &JobRequest,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<JobHandle, CloudError> {
        self.check_token().await?;
        self.check_allowance().await?;
        let sent = self.transport.upload(&self.base_url, &self.token(), audio_path, request, on_progress).await;
        if sent == Err(CloudError::SignInRequired) {
            if let Some(g) = &self.guard {
                g.token_refused().await;
            }
        }
        sent
    }
}

/// The default transport: streams the file with reqwest from this process.
pub struct ReqwestTransport {
    client: Client,
}

impl ReqwestTransport {
    pub fn new() -> Self {
        Self { client: build_client() }
    }
}

impl Default for ReqwestTransport {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl UploadTransport for ReqwestTransport {
    async fn upload(
        &self,
        base_url: &str,
        token: &str,
        audio_path: &Path,
        request: &JobRequest,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<JobHandle, CloudError> {
        let file = tokio::fs::File::open(audio_path)
            .await
            .map_err(|e| CloudError::Service(format!("Could not read the recording: {e}")))?;
        let len = file.metadata().await.map_err(|e| CloudError::Service(e.to_string()))?.len();
        // Streamed, not read into memory: an hour of audio is tens of MB and this runs on phones.
        // The stream must be 'static, so it counts into an atomic and the loop below reports it.
        let sent = Arc::new(AtomicU64::new(0));
        let counter = sent.clone();
        let stream = ReaderStream::new(file).map(move |chunk| {
            if let Ok(bytes) = &chunk {
                counter.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            chunk
        });
        let audio = multipart::Part::stream_with_length(Body::wrap_stream(stream), len)
            .file_name("audio")
            .mime_str("application/octet-stream")
            .map_err(|e| CloudError::Service(e.to_string()))?;
        let metadata = serde_json::to_string(request).map_err(|e| CloudError::Service(e.to_string()))?;
        // Metadata first so the service can reject a bad request before reading the audio.
        let form = multipart::Form::new().text("metadata", metadata).part("audio", audio);
        let send = self
            .client
            .post(format!("{}/v1/jobs", base_url.trim_end_matches('/')))
            .bearer_auth(token)
            .header(CLIENT_HEADER, client_header())
            .multipart(form)
            .send();
        tokio::pin!(send);
        on_progress(0, len);
        let res = loop {
            tokio::select! {
                r = &mut send => break r.map_err(network)?,
                _ = tokio::time::sleep(Duration::from_millis(500)) => on_progress(sent.load(Ordering::Relaxed).min(len), len),
            }
        };
        if !res.status().is_success() {
            return Err(fail(res).await);
        }
        on_progress(len, len);
        res.json::<JobHandle>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))
    }
}

/// Maps a non-success response to the error the UI can show. The service answers
/// `{ "error": "...", "code": "..." }`; anything else is reported by status alone, never by body,
/// so a proxy's HTML error page does not end up in a sentence the person reads.
pub(crate) async fn fail(res: Response) -> CloudError {
    let status = res.status();
    if status == StatusCode::UNAUTHORIZED {
        return CloudError::SignInRequired;
    }
    let retry_after = res
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    let body = res.json::<serde_json::Value>().await.ok();
    let text = |key: &str| body.as_ref().and_then(|v| v.get(key)).and_then(|e| e.as_str()).map(str::to_string);
    match (status.as_u16(), text("code").as_deref()) {
        (426, _) => CloudError::UpgradeRequired { min_version: text("minVersion") },
        (402, Some("no_plan")) => CloudError::NoPlan,
        (402, Some("quota_exceeded")) => CloudError::QuotaExceeded,
        (503, Some("capacity")) => CloudError::Capacity,
        (429, _) => CloudError::RateLimited { retry_after_secs: retry_after.unwrap_or(0) },
        // `/v1/outcomes` refuses a long transcript with its own sentence; only an upload is "a recording".
        (413, Some("too_long")) => CloudError::Service(text("error").unwrap_or_else(|| "The transcript is too long for Skjald Cloud.".into())),
        (413, _) => CloudError::Service("The recording is too large for Skjald Cloud.".into()),
        _ => CloudError::Service(text("error").unwrap_or_else(|| format!("HTTP {}", status.as_u16()))),
    }
}

pub(crate) fn network(e: reqwest::Error) -> CloudError {
    CloudError::Service(format!("Could not reach Skjald Cloud: {e}"))
}

#[async_trait]
impl CloudProcessor for HttpCloudProcessor {
    async fn submit(&self, audio_path: &Path, request: &JobRequest) -> Result<JobHandle, CloudError> {
        self.submit_with_progress(audio_path, request, &|_, _| {}).await
    }

    async fn status(&self, job: &JobHandle) -> Result<JobStatus, CloudError> {
        let res = self.authed(self.client.get(self.url(&format!("/v1/jobs/{}", job.job_id)))).send().await.map_err(network)?;
        if !res.status().is_success() {
            return Err(self.fail(res).await);
        }
        res.json::<JobStatus>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))
    }

    async fn result(&self, job: &JobHandle) -> Result<JobResult, CloudError> {
        let res = self.authed(self.client.get(self.url(&format!("/v1/jobs/{}/result", job.job_id)))).send().await.map_err(network)?;
        if !res.status().is_success() {
            return Err(self.fail(res).await);
        }
        res.json::<JobResult>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))
    }

    async fn delete(&self, job: &JobHandle) -> Result<(), CloudError> {
        let res = self.authed(self.client.delete(self.url(&format!("/v1/jobs/{}", job.job_id)))).send().await.map_err(network)?;
        // Already gone is the outcome we wanted.
        if res.status().is_success() || res.status() == StatusCode::NOT_FOUND {
            return Ok(());
        }
        Err(self.fail(res).await)
    }
}

/// Polls until the job is done, reports progress, fetches the result and then deletes the job
/// (the service also expires it, but the audio-free record should not linger). A failed job
/// surfaces the service's reason; `transcribed_until` is passed along so the Processing screen
/// can say how far the write-up got.
pub async fn run_to_completion<P, F, C>(
    processor: &P,
    audio_path: &Path,
    request: &JobRequest,
    poll_every: Duration,
    on_progress: F,
    is_cancelled: C,
) -> Result<JobResult, CloudError>
where
    P: CloudProcessor + ?Sized,
    F: FnMut(&JobStatus) + Send,
    C: Fn() -> bool + Send,
{
    run_with_retry_budget(processor, audio_path, request, poll_every, STATUS_RETRY_BUDGET, on_progress, is_cancelled).await
}

/// [`run_to_completion`] with the status retry budget spelled out (tests use a short one).
pub async fn run_with_retry_budget<P, F, C>(
    processor: &P,
    audio_path: &Path,
    request: &JobRequest,
    poll_every: Duration,
    retry_budget: Duration,
    mut on_progress: F,
    is_cancelled: C,
) -> Result<JobResult, CloudError>
where
    P: CloudProcessor + ?Sized,
    F: FnMut(&JobStatus) + Send,
    C: Fn() -> bool + Send,
{
    let job = processor.submit(audio_path, request).await?;
    // When the current run of status errors began. A success clears it, so a job is only given
    // up on after `retry_budget` of *continuous* failure.
    let mut failing_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(poll_every).await;
        if is_cancelled() {
            // Stop paying for it and take the uploaded audio off the service.
            let _ = processor.delete(&job).await;
            return Err(CloudError::Cancelled);
        }
        match processor.status(&job).await {
            Ok(status) => {
                failing_since = None;
                on_progress(&status);
                match status.status {
                    JobState::Done => break,
                    // The service has no detail in /status; the result route carries the reason.
                    JobState::Failed => {
                        return Err(match processor.result(&job).await.err() {
                            // Re-checked against the real duration once it is known.
                            Some(CloudError::Service(m)) if m.contains("quota_exceeded") => CloudError::QuotaExceeded,
                            Some(e) => e,
                            None => CloudError::Service("The write-up failed".into()),
                        })
                    }
                    // Cancelled from here (DELETE) or from another device: nothing will come.
                    JobState::Cancelled => return Err(CloudError::Cancelled),
                    _ => {}
                }
            }
            // A dropped connection mid-poll (or the app having been suspended) must not lose a
            // job that is still running upstairs.
            Err(CloudError::Service(_)) if failing_since.get_or_insert_with(Instant::now).elapsed() < retry_budget => {}
            Err(e) => return Err(e),
        }
    }
    // The job is done and paid for: ride out a connection that is still coming back.
    let fetch_started = Instant::now();
    let result = loop {
        match processor.result(&job).await {
            Ok(r) => break r,
            Err(CloudError::Service(_)) if fetch_started.elapsed() < retry_budget => tokio::time::sleep(poll_every).await,
            Err(e) => return Err(e),
        }
    };
    // Best effort: the result is already ours, and the service sweeps what is left.
    let _ = processor.delete(&job).await;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        extract::{Multipart, Path as AxPath, State},
        http::{HeaderMap, StatusCode},
        routing::{delete, get, post},
        Json, Router,
    };
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Seen {
        metadata: Option<serde_json::Value>,
        audio_bytes: usize,
        content_length: Option<usize>,
        field_order: Vec<String>,
        polls: usize,
        deleted: bool,
        /// `X-Skjald-Client` of every request that reached the service.
        clients: Vec<Option<String>>,
    }

    fn note(s: &State<Arc<Mutex<Seen>>>, h: &HeaderMap) {
        s.lock().unwrap().clients.push(h.get("x-skjald-client").and_then(|v| v.to_str().ok()).map(str::to_string));
    }

    async fn serve(fail_status: bool) -> (String, Arc<Mutex<Seen>>) {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let app = Router::new()
            .route(
                "/v1/jobs",
                post(|State(s): State<Arc<Mutex<Seen>>>, h: HeaderMap, mut m: Multipart| async move {
                    note(&State(s.clone()), &h);
                    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer tok") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    s.lock().unwrap().content_length = h.get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
                    while let Some(f) = m.next_field().await.unwrap() {
                        let name = f.name().unwrap().to_string();
                        s.lock().unwrap().field_order.push(name.clone());
                        let data = f.bytes().await.unwrap();
                        let mut g = s.lock().unwrap();
                        if name == "metadata" {
                            g.metadata = Some(serde_json::from_slice(&data).unwrap());
                        } else {
                            g.audio_bytes = data.len();
                        }
                    }
                    (StatusCode::ACCEPTED, Json(json!({"jobId":"j1"})))
                }),
            )
            .route(
                "/v1/jobs/:id",
                get(move |State(s): State<Arc<Mutex<Seen>>>, h: HeaderMap, AxPath(id): AxPath<String>| async move {
                    note(&State(s.clone()), &h);
                    if h.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer tok") {
                        return (StatusCode::UNAUTHORIZED, Json(json!({"error":"Unauthorized"})));
                    }
                    if id.starts_with("00000000") {
                        return (StatusCode::NOT_FOUND, Json(json!({"error":"No such job"})));
                    }
                    let n = { let mut g = s.lock().unwrap(); g.polls += 1; g.polls };
                    let status = if fail_status { "failed" } else if n < 3 { "transcribing" } else { "done" };
                    (StatusCode::OK, Json(json!({"status": status, "transcribedUntil": n as f64 * 10.0})))
                })
                .delete(|State(s): State<Arc<Mutex<Seen>>>, h: HeaderMap| async move {
                    note(&State(s.clone()), &h);
                    s.lock().unwrap().deleted = true;
                    StatusCode::NO_CONTENT
                }),
            )
            .route(
                "/v1/jobs/:id/result",
                get(move || async move {
                    if fail_status {
                        (StatusCode::CONFLICT, Json(json!({"error":"Failed: OpenRouter 500"})))
                    } else {
                        (StatusCode::OK, Json(json!({
                            "transcript":[{"start":0.0,"end":5.0,"speaker":null,"text":"alpha"}],
                            "outcome":{"summary":"S","decisions":[],"actions":[{"t":3.0,"text":"Ship","owner":"Anna"}]}
                        })))
                    }
                }),
            )
            .route("/unused", delete(|| async {}))
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn request() -> JobRequest {
        JobRequest {
            language: "auto".into(),
            vocabulary: vec!["Skjald".into()],
            markers_ms: vec![1500],
            source: "mac".into(),
            summary_language: None,
        }
    }

    fn audio() -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        std::io::Write::write_all(&mut f, &vec![7u8; 200_000]).unwrap();
        f
    }

    #[tokio::test]
    async fn uploads_polls_fetches_and_deletes() {
        let (url, seen) = serve(false).await;
        let p = HttpCloudProcessor::new(format!("{url}/"), "tok");
        let f = audio();
        let mut progress = vec![];
        let r = run_to_completion(&p, f.path(), &request(), Duration::from_millis(5), |s| progress.push(s.transcribed_until), || false).await.unwrap();
        assert_eq!(r.transcript[0].text, "alpha");
        assert_eq!(r.outcome["actions"][0]["owner"], "Anna");
        assert_eq!(progress, vec![10.0, 20.0, 30.0]);
        let g = seen.lock().unwrap();
        assert_eq!(g.audio_bytes, 200_000);
        assert_eq!(g.metadata.as_ref().unwrap()["markersMs"], json!([1500]));
        assert!(g.metadata.as_ref().unwrap().get("summaryLanguage").is_none());
        assert!(g.deleted);
        // contract-v2: metadata first, then audio, with a Content-Length.
        assert_eq!(g.field_order, vec!["metadata", "audio"]);
        assert!(g.content_length.unwrap() > 200_000);
        // Every request (probe, upload, polls, delete) says which client it is.
        let expected = client_header();
        assert!(g.clients.len() >= 6, "{:?}", g.clients);
        assert!(g.clients.iter().all(|c| c.as_deref() == Some(expected.as_str())), "{:?}", g.clients);
    }

    #[tokio::test]
    async fn upload_progress_ends_at_the_file_size() {
        let (url, _) = serve(false).await;
        let p = HttpCloudProcessor::new(url, "tok");
        let last = Arc::new(Mutex::new((0u64, 0u64)));
        let l = last.clone();
        p.submit_with_progress(audio().path(), &request(), &move |sent, total| *l.lock().unwrap() = (sent, total)).await.unwrap();
        assert_eq!(*last.lock().unwrap(), (200_000, 200_000));
    }

    /// A service that answers every upload with `code`, and 404 (a good token) to the probe.
    async fn serve_refusing(code: u16, body: serde_json::Value, retry_after: Option<&'static str>) -> String {
        let app = Router::new()
            .route(
                "/v1/jobs",
                post(move |upload: axum::body::Bytes| async move {
                    // A well-behaved refusal: the body is read before answering, so the client
                    // sees the answer and not a reset connection.
                    let _ = upload.len();
                    let mut h = HeaderMap::new();
                    if let Some(r) = retry_after {
                        h.insert("retry-after", r.parse().unwrap());
                    }
                    (StatusCode::from_u16(code).unwrap(), h, Json(body))
                }),
            )
            .route("/v1/jobs/:id", get(|| async { (StatusCode::NOT_FOUND, Json(json!({"error":"No such job"}))) }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn plan_quota_capacity_and_rate_limits_are_their_own_errors() {
        let submit = |url: String| async move { HttpCloudProcessor::new(url, "tok").submit(audio().path(), &request()).await };
        let u = serve_refusing(402, json!({"error":"x","code":"no_plan"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::NoPlan));
        let u = serve_refusing(402, json!({"error":"x","code":"quota_exceeded"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::QuotaExceeded));
        let u = serve_refusing(503, json!({"error":"x","code":"capacity"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::Capacity));
        let u = serve_refusing(429, json!({"error":"slow down"}), Some("42")).await;
        assert_eq!(submit(u).await, Err(CloudError::RateLimited { retry_after_secs: 42 }));
        let u = serve_refusing(429, json!({"error":"slow down"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::RateLimited { retry_after_secs: 0 }));
        // A 503 that is not the spend limit stays a plain service error.
        let u = serve_refusing(503, json!({"error":"down"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::Service("down".into())));
        assert!(CloudError::QuotaExceeded.to_string().contains("words for this month are used up"));
        assert_eq!(CloudError::NoPlan.to_string(), "Skjald Cloud needs a plan. Your free words are used up.");
        assert_eq!(CloudError::SignInRequired.to_string(), "Sign in to use Skjald Cloud");
        assert_eq!(CloudError::UpgradeRequired { min_version: None }.to_string(), "Update Skjald to keep using Cloud");
        // 402 keeps its code mapping when the service adds resetsAt.
        let u = serve_refusing(402, json!({"error":"x","code":"quota_exceeded","tier":"starter","resetsAt":"2026-11-01T00:00:00Z"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::QuotaExceeded));
        let u = serve_refusing(426, json!({"error":"old","code":"upgrade_required","minVersion":"0.5.0","platform":"ios"}), None).await;
        assert_eq!(submit(u).await, Err(CloudError::UpgradeRequired { min_version: Some("0.5.0".into()) }));
    }

    struct Counting(Arc<Mutex<usize>>);
    #[async_trait]
    impl SessionGuard for Counting {
        async fn token_refused(&self) {
            *self.0.lock().unwrap() += 1;
        }
    }

    #[tokio::test]
    async fn a_refused_token_tells_the_guard_and_is_sign_in_required() {
        let (url, seen) = serve(false).await;
        let refused = Arc::new(Mutex::new(0usize));
        let p = HttpCloudProcessor::new(url.clone(), "stale").with_session_guard(Arc::new(Counting(refused.clone())));
        assert_eq!(p.submit(audio().path(), &request()).await, Err(CloudError::SignInRequired));
        assert_eq!(*refused.lock().unwrap(), 1);
        assert!(seen.lock().unwrap().metadata.is_none(), "no audio was sent");
        // The same on a poll mid-job.
        let e = p.status(&JobHandle { job_id: "j1".into() }).await.unwrap_err();
        assert_eq!(e, CloudError::SignInRequired);
        assert_eq!(*refused.lock().unwrap(), 2);
        // The right token never bothers the guard.
        let ok = HttpCloudProcessor::new(url, "tok").with_session_guard(Arc::new(Counting(refused.clone())));
        assert!(ok.submit(audio().path(), &request()).await.is_ok());
        assert_eq!(*refused.lock().unwrap(), 2);
    }

    /// Status fails `fail_first` times (a suspended app coming back), then the job is done.
    struct Flaky {
        fail_first: usize,
        calls: Mutex<usize>,
    }
    #[async_trait]
    impl CloudProcessor for Flaky {
        async fn submit(&self, _: &Path, _: &JobRequest) -> Result<JobHandle, CloudError> {
            Ok(JobHandle { job_id: "j".into() })
        }
        async fn status(&self, _: &JobHandle) -> Result<JobStatus, CloudError> {
            let mut c = self.calls.lock().unwrap();
            *c += 1;
            if *c <= self.fail_first {
                Err(CloudError::Service("Could not reach Skjald Cloud: offline".into()))
            } else {
                Ok(JobStatus { status: JobState::Done, transcribed_until: 1.0 })
            }
        }
        async fn result(&self, _: &JobHandle) -> Result<JobResult, CloudError> {
            Ok(JobResult { transcript: vec![], speakers: vec![], outcome: json!({"summary":"S"}) })
        }
        async fn delete(&self, _: &JobHandle) -> Result<(), CloudError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn status_errors_are_ridden_out_by_wall_clock_not_by_count() {
        // Far more failures than the old five-try limit, inside the time budget: the job survives.
        let p = Flaky { fail_first: 30, calls: Mutex::new(0) };
        let r = run_with_retry_budget(&p, Path::new("x"), &request(), Duration::from_millis(2), Duration::from_secs(30), |_| {}, || false).await;
        assert!(r.is_ok());
        // Continuous failure past the budget gives up with the service's error.
        let p = Flaky { fail_first: usize::MAX, calls: Mutex::new(0) };
        let e = run_with_retry_budget(&p, Path::new("x"), &request(), Duration::from_millis(5), Duration::from_millis(60), |_| {}, || false).await.unwrap_err();
        assert!(matches!(e, CloudError::Service(m) if m.starts_with("Could not reach")));
    }

    #[tokio::test]
    async fn a_job_that_fails_on_quota_is_a_quota_error() {
        struct QuotaFail;
        #[async_trait]
        impl CloudProcessor for QuotaFail {
            async fn submit(&self, _: &Path, _: &JobRequest) -> Result<JobHandle, CloudError> {
                Ok(JobHandle { job_id: "j".into() })
            }
            async fn status(&self, _: &JobHandle) -> Result<JobStatus, CloudError> {
                Ok(JobStatus { status: JobState::Failed, transcribed_until: 0.0 })
            }
            async fn result(&self, _: &JobHandle) -> Result<JobResult, CloudError> {
                Err(CloudError::Service("quota_exceeded".into()))
            }
            async fn delete(&self, _: &JobHandle) -> Result<(), CloudError> {
                Ok(())
            }
        }
        let e = run_to_completion(&QuotaFail, Path::new("x"), &request(), Duration::from_millis(1), |_| {}, || false).await.unwrap_err();
        assert_eq!(e, CloudError::QuotaExceeded);
    }

    #[tokio::test]
    async fn cancelling_deletes_the_job_on_the_service() {
        let (url, seen) = serve(false).await;
        let p = HttpCloudProcessor::new(url, "tok");
        let e = run_to_completion(&p, audio().path(), &request(), Duration::from_millis(5), |_| {}, || true).await.unwrap_err();
        assert_eq!(e, CloudError::Cancelled);
        assert!(seen.lock().unwrap().deleted);
    }

    #[tokio::test]
    async fn a_wrong_token_is_not_signed_in() {
        let (url, _) = serve(false).await;
        let p = HttpCloudProcessor::new(url, "wrong");
        assert_eq!(p.submit(audio().path(), &request()).await, Err(CloudError::SignInRequired));
        // The audio is never opened, let alone sent, for a token the service refuses.
        assert_eq!(p.submit(Path::new("/nonexistent.m4a"), &request()).await, Err(CloudError::SignInRequired));
    }

    #[tokio::test]
    async fn a_failed_job_says_why() {
        let (url, _seen) = serve(true).await;
        let p = HttpCloudProcessor::new(url, "tok");
        let e = run_to_completion(&p, audio().path(), &request(), Duration::from_millis(5), |_| {}, || false).await.unwrap_err();
        assert_eq!(e, CloudError::Service("Failed: OpenRouter 500".into()));
    }

    #[tokio::test]
    async fn an_unreachable_service_is_a_service_error_and_a_missing_file_sends_nothing() {
        let p = HttpCloudProcessor::new("http://127.0.0.1:1", "tok");
        assert!(matches!(p.submit(audio().path(), &request()).await, Err(CloudError::Service(m)) if m.starts_with("Could not reach")));
        let (url, seen) = serve(false).await;
        let p = HttpCloudProcessor::new(url, "tok");
        assert!(p.submit(Path::new("/nonexistent.m4a"), &request()).await.is_err());
        assert!(seen.lock().unwrap().metadata.is_none());
    }

    #[tokio::test]
    async fn an_used_up_trial_or_plan_is_refused_before_any_audio_is_sent() {
        async fn svc(me: serde_json::Value) -> (String, Arc<Mutex<usize>>) {
            let posts = Arc::new(Mutex::new(0usize));
            let p = posts.clone();
            let app = Router::new()
                // Reads the whole upload before answering, as the real service does. A handler that
                // answers without reading it races the client's body write (broken pipe, about
                // one run in three on a busy machine).
                .route("/v1/jobs", post(move |_body: axum::body::Bytes| { let p = p.clone(); async move { *p.lock().unwrap() += 1; (StatusCode::ACCEPTED, Json(json!({"jobId":"j"}))) } }))
                .route("/v1/jobs/:id", get(|| async { (StatusCode::NOT_FOUND, Json(json!({"error":"No such job"}))) }))
                .route("/v1/me", get(move || { let me = me.clone(); async move { Json(me) } }));
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            (format!("http://{addr}"), posts)
        }
        let usage = |w: u64, l: u64| json!({"words": w, "limitWords": l, "periodStart":"2026-10-01T00:00:00Z", "periodEnd":"2026-11-01T00:00:00Z"});
        let tier = json!({"id":"starter","name":"Starter","wordsPerPeriod":100000});
        // No tier and no trial words left: no plan.
        let (u, posts) = svc(json!({"tier":null,"subscription":null,"usage":usage(10000, 10000),"trial":{"wordsLeft":0}})).await;
        assert_eq!(HttpCloudProcessor::new(u, "t").submit(audio().path(), &request()).await, Err(CloudError::NoPlan));
        // A tier whose words for the period are used.
        let (u, _) = svc(json!({"tier":tier,"usage":usage(100000, 100000),"trial":null})).await;
        assert_eq!(HttpCloudProcessor::new(u, "t").submit(audio().path(), &request()).await, Err(CloudError::QuotaExceeded));
        assert_eq!(*posts.lock().unwrap(), 0);
        // Words left (trial or tier), or numbers missing: the upload goes ahead.
        let (u, posts) = svc(json!({"tier":null,"usage":usage(0, 0),"trial":{"wordsLeft":9000}})).await;
        assert!(HttpCloudProcessor::new(u, "t").submit(audio().path(), &request()).await.is_ok());
        let (u, _) = svc(json!({"tier":tier,"usage":usage(10, 100000),"trial":null})).await;
        assert!(HttpCloudProcessor::new(u, "t").submit(audio().path(), &request()).await.is_ok());
        let (u, _) = svc(json!({"account":{}})).await;
        assert!(HttpCloudProcessor::new(u, "t").submit(audio().path(), &request()).await.is_ok());
        assert_eq!(*posts.lock().unwrap(), 1);
        // A static key skips the check altogether (the service would answer 403 anyway).
        let (u, posts) = svc(json!({"tier":null,"trial":{"wordsLeft":0}})).await;
        assert!(HttpCloudProcessor::new(u, "t").with_static_key(true).submit(audio().path(), &request()).await.is_ok());
        assert_eq!(*posts.lock().unwrap(), 1);
    }

    /// Against a real `cloud/` service, which needs Postgres and an OpenRouter key, so it only runs on request:
    /// `CLOUD_TEST_URL=http://localhost:8787 CLOUD_TEST_TOKEN=... CLOUD_TEST_AUDIO=speech.wav cargo test -p skjald --lib live_ -- --ignored`
    #[tokio::test]
    #[ignore]
    async fn live_service_round_trip() {
        let (url, token, audio) = (
            std::env::var("CLOUD_TEST_URL").expect("CLOUD_TEST_URL"),
            std::env::var("CLOUD_TEST_TOKEN").expect("CLOUD_TEST_TOKEN"),
            std::env::var("CLOUD_TEST_AUDIO").expect("CLOUD_TEST_AUDIO"),
        );
        let p = HttpCloudProcessor::new(url, token);
        let mut seen = vec![];
        let r = run_to_completion(&p, Path::new(&audio), &request(), Duration::from_secs(1), |s| seen.push(s.transcribed_until), || false)
            .await
            .unwrap();
        assert!(!r.transcript.is_empty());
        assert!(r.outcome["summary"].as_str().map_or(false, |s| !s.is_empty()));
        // The result must read back through the app's own outcome parser.
        let md = crate::cloud_run::outcome_to_markdown(&r.outcome);
        let parsed = crate::webhooks::outcome::parse_outcome_markdown(&md);
        assert!(!parsed.summary.trim().is_empty());
        println!("lines={} progress={:?} outcome={}", r.transcript.len(), seen, r.outcome);
    }

    #[tokio::test]
    async fn a_413_for_a_long_transcript_does_not_call_it_a_recording() {
        // A real response from a throwaway local server, so it is the type `fail` receives in use.
        async fn respond(body: &'static str) -> Response {
            let app = Router::new().route(
                "/",
                get(move || async move { (StatusCode::PAYLOAD_TOO_LARGE, [("content-type", "application/json")], body) }),
            );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            reqwest::get(format!("http://{addr}/")).await.unwrap()
        }
        let long = fail(respond(r#"{"error":"The transcript is longer than 60000 words","code":"too_long"}"#).await).await;
        assert_eq!(long, CloudError::Service("The transcript is longer than 60000 words".into()));
        let upload = fail(respond(r#"{"error":"The audio file is too large"}"#).await).await;
        assert_eq!(upload, CloudError::Service("The recording is too large for Skjald Cloud.".into()));
    }
}
