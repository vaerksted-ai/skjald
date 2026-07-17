//! Minimal MCP (Model Context Protocol) stdio server exposing Skjald's local
//! REST API (`docs/local-api.md`) as tools. This is a thin proxy: it holds no
//! database connection of its own and reuses the REST API's existing auth,
//! rate limiting, and error handling.
//!
//! Never write to stdout here (no `println!`/`print!`) — stdout is the
//! JSON-RPC channel for the stdio transport. All diagnostics go to stderr via
//! `env_logger`.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::{tool, tool_handler, tool_router, ServiceExt};
use rmcp::schemars;
use serde::Deserialize;

#[derive(Clone)]
struct Skjald {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ListMeetingsParams {
    /// Maximum number of meetings to return. Defaults to 50.
    #[serde(default)]
    limit: Option<i64>,
    /// Number of meetings to skip. Defaults to 0.
    #[serde(default)]
    offset: Option<i64>,
}

fn default_include() -> Vec<String> {
    vec!["summary".to_string()]
}

#[derive(Deserialize, schemars::JsonSchema)]
struct GetMeetingParams {
    /// The meeting id.
    meeting_id: String,
    /// Which extra parts to include beyond the meeting's metadata (which is always
    /// returned): "summary", "transcript". Defaults to ["summary"]. Add "transcript" only
    /// when you need the raw transcript text -- it can be long and is paginated via
    /// `limit`/`offset` below.
    #[serde(default = "default_include")]
    include: Vec<String>,
    /// Maximum number of transcript segments to return, if "transcript" is included.
    /// Defaults to 50, capped at 200.
    #[serde(default)]
    limit: Option<i64>,
    /// Number of transcript segments to skip, if "transcript" is included. Defaults to 0.
    #[serde(default)]
    offset: Option<i64>,
}

fn page_query(limit: Option<i64>, offset: Option<i64>) -> String {
    let mut parts = Vec::new();
    if let Some(limit) = limit {
        parts.push(format!("limit={limit}"));
    }
    if let Some(offset) = offset {
        parts.push(format!("offset={offset}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

#[tool_router]
impl Skjald {
    async fn request(&self, path: &str) -> Result<(u16, String), String> {
        let url = format!("{}{}", self.base_url, path);
        let response = self
            .client
            .get(&url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .map_err(|err| {
                if err.is_connect() {
                    format!(
                        "Could not reach the Skjald local API at {}. Make sure the app is running and Local API is enabled in Settings -> Developer API.",
                        self.base_url
                    )
                } else {
                    format!("Request to the Skjald local API failed: {err}")
                }
            })?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| format!("Failed to read response body: {err}"))?;
        Ok((status, body))
    }

    async fn get(&self, path: &str) -> Result<String, String> {
        let (status, body) = self.request(path).await?;
        match status {
            200..=299 => Ok(body),
            401 => Err(
                "Unauthorized -- check that SKJALD_API_KEY is correct and not stale (regenerating the key in Settings invalidates the old one).".to_string(),
            ),
            404 => Err("Meeting not found.".to_string()),
            429 => Err("Rate limited by the local API -- wait a moment and retry.".to_string()),
            code => Err(format!("Skjald local API returned {code}: {body}")),
        }
    }

    /// Like `get`, but a 404 resolves to `Ok(None)` instead of an error. Only appropriate
    /// once the caller already knows the meeting itself exists (e.g. its metadata fetch
    /// already succeeded), since a 404 here otherwise can't be told apart from "meeting not
    /// found".
    async fn get_optional(&self, path: &str) -> Result<Option<String>, String> {
        let (status, body) = self.request(path).await?;
        match status {
            200..=299 => Ok(Some(body)),
            404 => Ok(None),
            401 => Err(
                "Unauthorized -- check that SKJALD_API_KEY is correct and not stale (regenerating the key in Settings invalidates the old one).".to_string(),
            ),
            429 => Err("Rate limited by the local API -- wait a moment and retry.".to_string()),
            code => Err(format!("Skjald local API returned {code}: {body}")),
        }
    }

    fn parse(raw: &str, what: &str) -> Result<serde_json::Value, String> {
        serde_json::from_str(raw).map_err(|err| format!("Failed to parse {what}: {err}"))
    }

    #[tool(description = "Check whether the Skjald local API is reachable.")]
    async fn check_connection(&self) -> Result<String, String> {
        self.get("/health").await
    }

    #[tool(description = "List meetings, newest first.")]
    async fn list_meetings(
        &self,
        Parameters(ListMeetingsParams { limit, offset }): Parameters<ListMeetingsParams>,
    ) -> Result<String, String> {
        self.get(&format!("/meetings{}", page_query(limit, offset)))
            .await
    }

    #[tool(
        description = "Get a meeting by id. Always returns metadata; pass `include` to also \
            get its \"summary\" and/or \"transcript\" in the same call. `include` defaults to \
            [\"summary\"]."
    )]
    async fn get_meeting(
        &self,
        Parameters(GetMeetingParams {
            meeting_id,
            include,
            limit,
            offset,
        }): Parameters<GetMeetingParams>,
    ) -> Result<String, String> {
        let meeting = Self::parse(
            &self.get(&format!("/meetings/{meeting_id}")).await?,
            "meeting metadata",
        )?;
        let mut out = serde_json::json!({ "meeting": meeting });

        if include.iter().any(|part| part == "summary") {
            let summary = self
                .get_optional(&format!("/meetings/{meeting_id}/summary"))
                .await?
                .map(|raw| Self::parse(&raw, "meeting summary"))
                .transpose()?
                .unwrap_or(serde_json::Value::Null);
            out["summary"] = summary;
        }

        if include.iter().any(|part| part == "transcript") {
            let limit = Some(limit.unwrap_or(50).min(200));
            let transcript = Self::parse(
                &self
                    .get(&format!(
                        "/meetings/{meeting_id}/transcript{}",
                        page_query(limit, offset)
                    ))
                    .await?,
                "meeting transcript",
            )?;
            out["transcript"] = transcript;
        }

        serde_json::to_string(&out).map_err(|err| format!("Failed to serialize response: {err}"))
    }
}

#[tool_handler(
    name = "skjald-mcp",
    instructions = "Read-only access to Skjald meetings, transcripts, and summaries via the local REST API."
)]
impl rmcp::ServerHandler for Skjald {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    env_logger::init();

    let api_key = std::env::var("SKJALD_API_KEY").unwrap_or_default();
    if api_key.is_empty() {
        eprintln!(
            "SKJALD_API_KEY is not set. Get your key from Settings -> Developer API in the Skjald app, then set it in this server's environment."
        );
        std::process::exit(1);
    }
    let base_url = std::env::var("SKJALD_API_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:4757/api/v1".to_string());

    let server = Skjald {
        client: reqwest::Client::new(),
        base_url,
        api_key,
    };

    let service = server.serve((tokio::io::stdin(), tokio::io::stdout())).await?;
    service.waiting().await?;

    Ok(())
}
