//! Sign-in, refresh, disconnect and the merged event list, against a local mock of Google's and
//! Microsoft's endpoints. No account and no network.

use super::service::*;
use super::{store, Endpoints, Provider};
use crate::test_support::test_pool;
use chrono::{Duration, TimeZone, Utc};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Debug, Clone)]
struct Req {
    method: String,
    target: String,
    authorization: Option<String>,
    prefer: Option<String>,
    body: String,
}

/// A server that answers every request with `handler`'s (status, body) and records it.
async fn mock(handler: impl Fn(&Req) -> (u16, String) + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Req>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let handler = Arc::new(handler);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let (log, handler) = (log.clone(), handler.clone());
            tokio::spawn(async move {
                let mut data = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head_end, content_length) = loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    data.extend_from_slice(&chunk[..n]);
                    if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        break (pos + 4, len);
                    }
                };
                while data.len() < head_end + content_length {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    data.extend_from_slice(&chunk[..n]);
                }
                let head = String::from_utf8_lossy(&data[..head_end]).to_string();
                let mut lines = head.lines();
                let mut first = lines.next().unwrap_or("").split(' ');
                let (method, target) = (first.next().unwrap_or("").to_string(), first.next().unwrap_or("").to_string());
                let header = |name: &str| {
                    head.lines().find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                    })
                };
                let req = Req {
                    method,
                    target,
                    authorization: header("authorization"),
                    prefer: header("prefer"),
                    body: String::from_utf8_lossy(&data[head_end..]).to_string(),
                };
                let (status, body) = handler(&req);
                log.lock().unwrap().push(req);
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (base, seen)
}

fn ids() -> ClientIds {
    ClientIds {
        google_client_id: Some("gid.apps.googleusercontent.com".into()),
        google_client_secret: None,
        microsoft_client_id: Some("ms-app".into()),
    }
}

fn form(body: &str) -> std::collections::HashMap<String, String> {
    url::form_urlencoded::parse(body.as_bytes()).into_owned().collect()
}

fn state_of(auth_url: &str) -> String {
    url::Url::parse(auth_url).unwrap().query_pairs().find(|(k, _)| k == "state").unwrap().1.into_owned()
}

#[tokio::test]
async fn google_sign_in_stores_the_connection_and_sends_the_pkce_verifier() {
    let (base, seen) = mock(|r| {
        if r.target.starts_with("/google/token") {
            (200, r#"{"access_token":"at1","refresh_token":"rt1","expires_in":3600,"scope":"cal email"}"#.into())
        } else if r.target.starts_with("/google/userinfo") {
            (200, r#"{"email":"me@gmail.com"}"#.into())
        } else {
            (404, "{}".into())
        }
    })
    .await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);

    let request = begin_sign_in(Provider::Google, &ids(), &endpoints).unwrap();
    assert_eq!(request.callback_scheme, "com.googleusercontent.apps.gid");
    let callback = format!("{}:/oauth2redirect?code=the-code&state={}", request.callback_scheme, state_of(&request.auth_url));
    let email = complete_sign_in(&pool, &endpoints, &ids(), &request.flow_id, &callback).await.unwrap();
    assert_eq!(email, "me@gmail.com");

    let stored = store::get_connection(&pool, Provider::Google).await.unwrap().unwrap();
    assert_eq!((stored.email.as_str(), stored.access_token.as_str(), stored.refresh_token.as_str()), ("me@gmail.com", "at1", "rt1"));
    assert!(stored.token_expires_at > Utc::now() + Duration::minutes(50));

    let requests = seen.lock().unwrap().clone();
    let token = form(&requests.iter().find(|r| r.target.starts_with("/google/token")).unwrap().body);
    assert_eq!(token["grant_type"], "authorization_code");
    assert_eq!(token["code"], "the-code");
    assert_eq!(token["redirect_uri"], "com.googleusercontent.apps.gid:/oauth2redirect");
    assert!(token["code_verifier"].len() >= 43);
    assert!(!token.contains_key("client_secret"), "Google's iOS client has no secret");
    let userinfo = requests.iter().find(|r| r.target.starts_with("/google/userinfo")).unwrap();
    assert_eq!(userinfo.authorization.as_deref(), Some("Bearer at1"));

    // A flow can be completed once.
    assert!(complete_sign_in(&pool, &endpoints, &ids(), &request.flow_id, &callback).await.is_err());
}

#[tokio::test]
async fn a_wrong_state_or_missing_client_id_stops_the_sign_in() {
    let pool = test_pool().await;
    let endpoints = Endpoints::mock("http://127.0.0.1:1");
    let request = begin_sign_in(Provider::Microsoft, &ids(), &endpoints).unwrap();
    assert_eq!(request.callback_scheme, "skjald");
    let err = complete_sign_in(&pool, &endpoints, &ids(), &request.flow_id, "skjald://oauth/microsoft?code=c&state=forged")
        .await
        .unwrap_err();
    assert!(err.contains("state mismatch"));
    assert!(status(&pool, Provider::Microsoft).await.unwrap().is_none());

    let none = ClientIds::default();
    assert!(!none.is_configured(Provider::Google));
    assert_eq!(
        begin_sign_in(Provider::Google, &none, &endpoints).unwrap_err(),
        "Google Calendar isn't available in this version of Skjald."
    );
}

#[tokio::test]
async fn microsoft_sign_in_without_a_refresh_token_is_refused() {
    let (base, _) = mock(|r| {
        if r.target.starts_with("/microsoft/token") {
            (200, r#"{"access_token":"at","expires_in":3600,"scope":"x"}"#.into())
        } else {
            (200, r#"{"mail":null,"userPrincipalName":"me@corp.com"}"#.into())
        }
    })
    .await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);
    let request = begin_sign_in(Provider::Microsoft, &ids(), &endpoints).unwrap();
    let callback = format!("skjald://oauth/microsoft?code=c&state={}", state_of(&request.auth_url));
    let err = complete_sign_in(&pool, &endpoints, &ids(), &request.flow_id, &callback).await.unwrap_err();
    assert!(err.contains("did not return a refresh token"));
    assert!(status(&pool, Provider::Microsoft).await.unwrap().is_none());
}

#[tokio::test]
async fn an_expiring_token_is_refreshed_and_the_refresh_token_survives() {
    let (base, seen) = mock(|r| {
        if r.target.starts_with("/microsoft/token") {
            (200, r#"{"access_token":"fresh","expires_in":3600,"scope":"x"}"#.into())
        } else {
            (404, "{}".into())
        }
    })
    .await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);
    store::upsert_connection(&pool, Provider::Microsoft, "me@corp.com", "stale", "rt-keep", Utc::now() + Duration::seconds(30), "s")
        .await
        .unwrap();

    let (token, email) = valid_access_token(&pool, &endpoints, &ids(), Provider::Microsoft).await.unwrap().unwrap();
    assert_eq!((token.as_str(), email.as_str()), ("fresh", "me@corp.com"));
    let stored = store::get_connection(&pool, Provider::Microsoft).await.unwrap().unwrap();
    assert_eq!(stored.access_token, "fresh");
    assert_eq!(stored.refresh_token, "rt-keep");
    let sent = form(&seen.lock().unwrap()[0].body);
    assert_eq!(sent["grant_type"], "refresh_token");
    assert_eq!(sent["refresh_token"], "rt-keep");
    assert_eq!(sent["client_id"], "ms-app");

    // Still valid: no second request.
    valid_access_token(&pool, &endpoints, &ids(), Provider::Microsoft).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);

    // A refresh the provider refuses surfaces its answer.
    let (base, _) = mock(|_| (400, r#"{"error":"invalid_grant"}"#.into())).await;
    store::update_access_token(&pool, Provider::Microsoft, "stale", Utc::now() - Duration::hours(1)).await.unwrap();
    let err = valid_access_token(&pool, &Endpoints::mock(&base), &ids(), Provider::Microsoft).await.unwrap_err();
    assert!(err.contains("invalid_grant"));

    // Not connected is not an error.
    assert!(valid_access_token(&pool, &endpoints, &ids(), Provider::Google).await.unwrap().is_none());
}

#[tokio::test]
async fn upcoming_events_join_both_providers_and_drop_duplicates_and_the_past() {
    let now = Utc.with_ymd_and_hms(2026, 10, 2, 8, 0, 0).unwrap();
    let (base, seen) = mock(|r| {
        if r.target.starts_with("/google/events") {
            (200, r#"{"items":[
              {"id":"g-standup","summary":"Standup","start":{"dateTime":"2026-10-02T09:00:00Z"},"end":{"dateTime":"2026-10-02T09:15:00Z"},
               "attendees":[{"email":"me@gmail.com","self":true},{"email":"ann@x.com","displayName":"Ann"}]},
              {"id":"g-past","summary":"Over","start":{"dateTime":"2026-10-02T06:00:00Z"},"end":{"dateTime":"2026-10-02T07:00:00Z"}}]}"#.into())
        } else if r.target.starts_with("/microsoft/calendarView") {
            (200, r#"{"value":[
              {"id":"m-standup","subject":"standup","start":{"dateTime":"2026-10-02T09:00:00.0000000"},"end":{"dateTime":"2026-10-02T09:15:00.0000000"},
               "onlineMeeting":{"joinUrl":"https://teams.microsoft.com/l/1"},"attendees":[{"emailAddress":{"name":"Bo","address":"bo@x.com"}}]},
              {"id":"m-kunde","subject":"Kunde","start":{"dateTime":"2026-10-02T07:30:00.0000000"},"end":{"dateTime":"2026-10-02T08:30:00.0000000"}}]}"#.into())
        } else {
            (404, "{}".into())
        }
    })
    .await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);
    let later = Utc::now() + Duration::hours(2);
    store::upsert_connection(&pool, Provider::Google, "me@gmail.com", "gat", "grt", later, "s").await.unwrap();
    store::upsert_connection(&pool, Provider::Microsoft, "me@corp.com", "mat", "mrt", later, "s").await.unwrap();

    let result = upcoming_events(&pool, &endpoints, &ids(), now, 10).await;
    assert!(result.failures.is_empty());
    let titles: Vec<_> = result.events.iter().map(|e| (e.id.as_str(), e.source.as_str())).collect();
    assert_eq!(titles, [("m-kunde", "microsoft"), ("g-standup", "google")]);
    let standup = &result.events[1];
    assert_eq!(standup.also_ids, ["m-standup"]);
    assert_eq!(standup.sources, ["google", "microsoft"]);
    assert_eq!(standup.meeting_link.as_deref(), Some("https://teams.microsoft.com/l/1"), "filled from the copy");
    assert_eq!(standup.attendees, ["Ann", "Bo"]);

    let requests = seen.lock().unwrap().clone();
    let graph = requests.iter().find(|r| r.target.starts_with("/microsoft/calendarView")).unwrap();
    assert_eq!(graph.prefer.as_deref(), Some("outlook.timezone=\"UTC\""));
    assert_eq!(graph.authorization.as_deref(), Some("Bearer mat"));
    assert!(requests.iter().find(|r| r.target.starts_with("/google/events")).unwrap().target.contains("singleEvents=true"));

    assert_eq!(upcoming_events(&pool, &endpoints, &ids(), now, 1).await.events.len(), 1, "limit");
}

#[tokio::test]
async fn a_failing_provider_adds_nothing_and_the_other_still_shows() {
    let (base, _) = mock(|r| {
        if r.target.starts_with("/google/events") {
            (401, "{}".into())
        } else {
            (200, r#"{"value":[{"id":"m1","subject":"Kunde","start":{"dateTime":"2026-10-02T09:00:00.0000000"},"end":{"dateTime":"2026-10-02T10:00:00.0000000"}}]}"#.into())
        }
    })
    .await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);
    let later = Utc::now() + Duration::hours(2);
    store::upsert_connection(&pool, Provider::Google, "g@x.com", "a", "r", later, "s").await.unwrap();
    store::upsert_connection(&pool, Provider::Microsoft, "m@x.com", "a", "r", later, "s").await.unwrap();
    let now = Utc.with_ymd_and_hms(2026, 10, 2, 8, 0, 0).unwrap();
    let result = upcoming_events(&pool, &endpoints, &ids(), now, 10).await;
    assert_eq!(result.events.len(), 1);
    assert_eq!(result.failures.len(), 1);
    assert_eq!(result.failures[0].0, Provider::Google);
}

#[tokio::test]
async fn disconnect_revokes_google_and_deletes_the_row() {
    let (base, seen) = mock(|_| (200, "{}".into())).await;
    let (endpoints, pool) = (Endpoints::mock(&base), test_pool().await);
    let later = Utc::now() + Duration::hours(1);
    store::upsert_connection(&pool, Provider::Google, "g@x.com", "tok", "r", later, "s").await.unwrap();
    store::upsert_connection(&pool, Provider::Microsoft, "m@x.com", "tok", "r", later, "s").await.unwrap();
    assert_eq!(status(&pool, Provider::Google).await.unwrap().unwrap().email, "g@x.com");

    disconnect(&pool, &endpoints, Provider::Google).await.unwrap();
    assert!(status(&pool, Provider::Google).await.unwrap().is_none());
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].target.starts_with("/google/revoke") && requests[0].method == "POST");
    assert_eq!(form(&requests[0].body)["token"], "tok");

    // Outlook has no revoke: local only. A failing revoke never blocks Google's disconnect either.
    disconnect(&pool, &endpoints, Provider::Microsoft).await.unwrap();
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(status(&pool, Provider::Microsoft).await.unwrap().is_none());
}
