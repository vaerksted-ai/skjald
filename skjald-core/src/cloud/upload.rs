//! How the service's answer to `POST /v1/jobs` is read when a host uploaded the audio itself (the
//! iPhone's background URLSession): the host reports the HTTP status and body, this turns them into
//! a job handle or the same `CloudError` a request made by this crate would have produced.

use serde::Deserialize;

use super::processing::{CloudError, JobHandle};

/// How the service's answer to `POST /v1/jobs` reads. 2xx carries `{jobId}`; 401 is "not signed
/// in"; anything else is the service's `{error}`, or the status when there is none (a proxy's HTML
/// page never ends up in a sentence the person reads).
pub fn interpret_answer(status: u16, body: Option<&str>) -> Result<JobHandle, CloudError> {
    if (200..300).contains(&status) {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Accepted {
            job_id: String,
        }
        return match body.and_then(|b| serde_json::from_str::<Accepted>(b).ok()) {
            Some(a) if !a.job_id.is_empty() => Ok(JobHandle { job_id: a.job_id }),
            _ => Err(CloudError::Service("Unexpected answer from Skjald Cloud".into())),
        };
    }
    let value = body.and_then(|b| serde_json::from_str::<serde_json::Value>(b).ok());
    let code = value.as_ref().and_then(|v| v.get("code")).and_then(|c| c.as_str());
    // The same answers `cloud_client::fail` maps for a request this process makes itself.
    match (status, code) {
        (401, _) => return Err(CloudError::SignInRequired),
        (402, Some("no_plan")) => return Err(CloudError::NoPlan),
        (402, Some("quota_exceeded")) => return Err(CloudError::QuotaExceeded),
        (426, _) => {
            let min_version = value.as_ref().and_then(|v| v.get("minVersion")).and_then(|m| m.as_str()).map(str::to_string);
            return Err(CloudError::UpgradeRequired { min_version });
        }
        (503, Some("capacity")) => return Err(CloudError::Capacity),
        _ => {}
    }
    let message = value
        .and_then(|v| v.get("error").and_then(|e| e.as_str().map(str::to_string)))
        .unwrap_or_else(|| format!("HTTP {status}"));
    Err(CloudError::Service(message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepted_answer_gives_the_job_id() {
        let h = interpret_answer(202, Some(r#"{"jobId":"abc"}"#)).unwrap();
        assert_eq!(h.job_id, "abc");
    }

    #[test]
    fn accepted_without_a_job_id_is_an_error() {
        assert!(matches!(interpret_answer(202, Some("{}")), Err(CloudError::Service(_))));
        assert!(matches!(interpret_answer(200, None), Err(CloudError::Service(_))));
    }

    #[test]
    fn unauthorized_means_sign_in_again() {
        assert!(matches!(interpret_answer(401, Some(r#"{"error":"x"}"#)), Err(CloudError::SignInRequired)));
    }

    #[test]
    fn plan_quota_capacity_and_upgrade_answers_keep_their_meaning() {
        assert!(matches!(interpret_answer(402, Some(r#"{"error":"x","code":"no_plan"}"#)), Err(CloudError::NoPlan)));
        assert!(matches!(interpret_answer(402, Some(r#"{"error":"x","code":"quota_exceeded"}"#)), Err(CloudError::QuotaExceeded)));
        assert!(matches!(interpret_answer(503, Some(r#"{"error":"x","code":"capacity"}"#)), Err(CloudError::Capacity)));
        match interpret_answer(426, Some(r#"{"error":"x","code":"upgrade_required","minVersion":"0.5.0"}"#)) {
            Err(CloudError::UpgradeRequired { min_version }) => assert_eq!(min_version.as_deref(), Some("0.5.0")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn service_error_text_is_used_and_html_is_not() {
        match interpret_answer(400, Some(r#"{"error":"Send the audio as multipart field 'audio'"}"#)) {
            Err(CloudError::Service(m)) => assert_eq!(m, "Send the audio as multipart field 'audio'"),
            other => panic!("{other:?}"),
        }
        match interpret_answer(502, Some("<html>Bad gateway</html>")) {
            Err(CloudError::Service(m)) => assert_eq!(m, "HTTP 502"),
            other => panic!("{other:?}"),
        }
    }
}
