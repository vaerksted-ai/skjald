//! The provider URLs, as a value so tests can point them at a local mock server.

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub google_auth: String,
    pub google_token: String,
    pub google_revoke: String,
    pub google_userinfo: String,
    pub google_events: String,
    pub microsoft_auth: String,
    pub microsoft_token: String,
    pub microsoft_me: String,
    pub microsoft_calendar_view: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            google_auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            google_token: "https://oauth2.googleapis.com/token".into(),
            google_revoke: "https://oauth2.googleapis.com/revoke".into(),
            google_userinfo: "https://www.googleapis.com/oauth2/v2/userinfo".into(),
            google_events: "https://www.googleapis.com/calendar/v3/calendars/primary/events".into(),
            microsoft_auth: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize".into(),
            microsoft_token: "https://login.microsoftonline.com/common/oauth2/v2.0/token".into(),
            microsoft_me: "https://graph.microsoft.com/v1.0/me".into(),
            microsoft_calendar_view: "https://graph.microsoft.com/v1.0/me/calendarView".into(),
        }
    }
}

impl Endpoints {
    /// Every URL on one local server (`base` like `http://127.0.0.1:4000`), for tests.
    pub fn mock(base: &str) -> Self {
        Endpoints {
            google_auth: format!("{base}/google/auth"),
            google_token: format!("{base}/google/token"),
            google_revoke: format!("{base}/google/revoke"),
            google_userinfo: format!("{base}/google/userinfo"),
            google_events: format!("{base}/google/events"),
            microsoft_auth: format!("{base}/microsoft/auth"),
            microsoft_token: format!("{base}/microsoft/token"),
            microsoft_me: format!("{base}/microsoft/me"),
            microsoft_calendar_view: format!("{base}/microsoft/calendarView"),
        }
    }
}
