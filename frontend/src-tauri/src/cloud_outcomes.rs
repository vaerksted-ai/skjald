//! "Write it up again" in cloud mode: `POST /v1/outcomes` (contract v3, "Outcomes without audio").
//! The stored transcript, with its speaker names, goes up as text; no audio is sent and no words
//! are counted (the service limits rewrites per day). The answer is stored by
//! `cloud_run::store_outcome`, exactly like the outcome of a job.
//!
//! The transcript text leaves the device here (the privacy copy for Cloud covers it). Names are the
//! speaker names the person sees ("Anna", "Speaker 2"); voice prints are never sent.

use std::time::Duration;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::cloud_client::{client_builder, fail, network, SessionGuard};
use crate::cloud_processing::CloudError;

/// The service's `MAX_OUTCOME_WORDS`; checked here so the person hears it before anything is sent.
pub const MAX_OUTCOME_WORDS: usize = 60_000;

/// One stored line: start in seconds, speaker name if any, text.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub speaker: Option<String>,
    pub text: String,
}

pub async fn load_lines(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<Line>, String> {
    let rows: Vec<(Option<f64>, Option<String>, String)> = sqlx::query_as(
        "SELECT t.audio_start_time, s.display_name, t.transcript
           FROM transcripts t LEFT JOIN speakers s ON s.id = t.speaker_id
          WHERE t.meeting_id = ?
          ORDER BY t.audio_start_time ASC, t.timestamp ASC",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
    .map_err(|e| format!("Failed to read the transcript: {e}"))?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, text)| !text.trim().is_empty())
        .map(|(start, speaker, text)| Line { start: start.unwrap_or(0.0).max(0.0), speaker, text })
        .collect())
}

pub fn word_count(lines: &[Line]) -> usize {
    lines.iter().map(|l| l.text.split_whitespace().count()).sum()
}

/// The request body. `language` is the transcript's language when known; `summaryLanguage` the
/// meeting's outcome language. Absent ones are left out and the service decides.
pub fn build_request(lines: &[Line], language: Option<&str>, summary_language: Option<&str>) -> Value {
    let mut body = json!({
        "transcript": lines
            .iter()
            .map(|l| json!({ "start": l.start, "speaker": l.speaker, "text": l.text.trim() }))
            .collect::<Vec<_>>(),
    });
    let present = |v: Option<&str>| v.map(str::trim).filter(|s| !s.is_empty() && *s != "auto" && *s != "auto-translate").map(str::to_string);
    if let Some(l) = present(language) {
        body["language"] = json!(l);
    }
    if let Some(l) = present(summary_language) {
        body["summaryLanguage"] = json!(l);
    }
    body
}

/// `POST {base}/v1/outcomes`. Returns the `outcome` object. Errors are the same strings the job
/// path shows (`CloudError`).
pub async fn post_outcome(base_url: &str, token: &str, body: &Value) -> Result<Value, CloudError> {
    let client = client_builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(180)).build().expect("reqwest client");
    let res = client
        .post(format!("{}/v1/outcomes", base_url.trim_end_matches('/')))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .map_err(network)?;
    if !res.status().is_success() {
        return Err(fail(res).await);
    }
    let v = res.json::<Value>().await.map_err(|e| CloudError::Service(format!("Unexpected answer: {e}")))?;
    v.get("outcome").cloned().filter(Value::is_object).ok_or_else(|| CloudError::Service("Unexpected answer: no outcome".into()))
}

/// Writes the meeting's outcome from its stored transcript in the cloud.
pub async fn write_again(pool: &SqlitePool, meeting_id: &str, summary_language: Option<&str>) -> Result<Value, CloudError> {
    let (url, token) = crate::cloud_run::connection(pool).await.ok_or(CloudError::NotSignedIn)?;
    let lines = load_lines(pool, meeting_id).await.map_err(CloudError::Service)?;
    if lines.is_empty() {
        return Err(CloudError::Service("There is no transcript to write an outcome from yet".into()));
    }
    if word_count(&lines) > MAX_OUTCOME_WORDS {
        return Err(CloudError::Service("This transcript is too long to write again in the cloud.".into()));
    }
    let language = crate::get_language_preference_internal();
    let result = post_outcome(&url, &token, &build_request(&lines, language.as_deref(), summary_language)).await;
    if matches!(result, Err(CloudError::SignInRequired)) {
        crate::cloud_account::AccountGuard { pool: pool.clone() }.token_refused().await;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::test_pool;
    use axum::{extract::State, http::{HeaderMap, StatusCode}, routing::post, Json, Router};
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_request_carries_lines_names_and_both_languages() {
        let lines = vec![
            Line { start: 1.5, speaker: Some("Anna".into()), text: " Hej ".into() },
            Line { start: 4.0, speaker: None, text: "Tak".into() },
        ];
        let b = build_request(&lines, Some("da"), Some("en"));
        assert_eq!(b["transcript"][0], json!({"start": 1.5, "speaker": "Anna", "text": "Hej"}));
        assert!(b["transcript"][1]["speaker"].is_null());
        assert_eq!((b["language"].as_str(), b["summaryLanguage"].as_str()), (Some("da"), Some("en")));
        let b = build_request(&lines, Some("auto"), None);
        assert!(b.get("language").is_none() && b.get("summaryLanguage").is_none(), "auto means: let the service decide");
    }

    #[tokio::test]
    async fn lines_come_from_the_stored_transcript_with_speaker_names() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'M', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO speakers (id, display_name, created_at, updated_at) VALUES ('s1', 'Anna', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')").execute(&pool).await.unwrap();
        for (id, start, text, sp) in [("a", 6.0, "second", None), ("b", 1.0, "first", Some("s1")), ("c", 9.0, "  ", None)] {
            sqlx::query("INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, speaker_id) VALUES (?, 'm1', ?, 't', ?, ?, ?)")
                .bind(id).bind(text).bind(start).bind(start + 1.0).bind(sp).execute(&pool).await.unwrap();
        }
        let lines = load_lines(&pool, "m1").await.unwrap();
        assert_eq!(lines.len(), 2, "blank lines are dropped");
        assert_eq!((lines[0].text.as_str(), lines[0].speaker.as_deref()), ("first", Some("Anna")));
        assert_eq!((lines[1].text.as_str(), lines[1].speaker.as_deref()), ("second", None));
        assert_eq!(word_count(&lines), 2);
    }

    async fn serve(status: u16, answer: Value) -> (String, Arc<Mutex<Option<(Value, Option<String>)>>>) {
        let seen: Arc<Mutex<Option<(Value, Option<String>)>>> = Arc::new(Mutex::new(None));
        let app = Router::new()
            .route(
                "/v1/outcomes",
                post(move |State(s): State<Arc<Mutex<Option<(Value, Option<String>)>>>>, h: HeaderMap, Json(b): Json<Value>| {
                    let answer = answer.clone();
                    async move {
                        *s.lock().unwrap() = Some((b, h.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string)));
                        (StatusCode::from_u16(status).unwrap(), Json(answer))
                    }
                }),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    #[tokio::test]
    async fn the_service_gets_the_transcript_and_the_outcome_comes_back() {
        let (base, seen) = serve(200, json!({"outcome": {"summary": "New", "decisions": [], "actions": []}})).await;
        let body = build_request(&[Line { start: 0.0, speaker: Some("Anna".into()), text: "hej".into() }], None, Some("da"));
        let outcome = post_outcome(&base, "tok", &body).await.unwrap();
        assert_eq!(outcome["summary"], "New");
        let (sent, auth) = seen.lock().unwrap().clone().unwrap();
        assert_eq!(sent["summaryLanguage"], "da");
        assert_eq!(sent["transcript"][0]["speaker"], "Anna");
        assert_eq!(auth.as_deref(), Some("Bearer tok"));
    }

    #[tokio::test]
    async fn errors_use_the_same_words_as_the_job_path() {
        let (base, _) = serve(429, json!({"error": "Too many rewrites today"})).await;
        let e = post_outcome(&base, "tok", &json!({"transcript": []})).await.unwrap_err();
        assert!(matches!(e, CloudError::RateLimited { .. }), "{e:?}");
        let (base, _) = serve(401, json!({"error": "Unauthorized"})).await;
        assert_eq!(post_outcome(&base, "tok", &json!({})).await.unwrap_err(), CloudError::SignInRequired);
        let (base, _) = serve(200, json!({"nope": 1})).await;
        assert!(matches!(post_outcome(&base, "tok", &json!({})).await, Err(CloudError::Service(_))));
    }

    #[tokio::test]
    async fn an_empty_transcript_is_refused_before_anything_is_sent() {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at) VALUES ('m1', 'M', '2026-10-01T00:00:00Z', '2026-10-01T00:00:00Z')").execute(&pool).await.unwrap();
        crate::retention::set_setting(&pool, crate::cloud_run::URL_KEY, "http://127.0.0.1:9").await.unwrap();
        crate::retention::set_setting(&pool, crate::cloud_run::TOKEN_KEY, "tok").await.unwrap();
        let e = write_again(&pool, "m1", None).await.unwrap_err();
        assert!(e.to_string().contains("no transcript"), "{e}");
    }
}
