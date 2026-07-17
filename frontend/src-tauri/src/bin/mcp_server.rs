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

#[derive(Deserialize, schemars::JsonSchema)]
struct MeetingIdParams {
    /// The meeting id.
    meeting_id: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct TranscriptParams {
    /// The meeting id.
    meeting_id: String,
    /// Maximum number of transcript segments to return. Defaults to 50.
    #[serde(default)]
    limit: Option<i64>,
    /// Number of transcript segments to skip. Defaults to 0.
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
    async fn get(&self, path: &str) -> Result<String, String> {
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

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|err| format!("Failed to read response body: {err}"))?;

        match status.as_u16() {
            200..=299 => Ok(body),
            401 => Err(
                "Unauthorized -- check that SKJALD_API_KEY is correct and not stale (regenerating the key in Settings invalidates the old one).".to_string(),
            ),
            404 => Err("Meeting not found.".to_string()),
            429 => Err("Rate limited by the local API -- wait a moment and retry.".to_string()),
            code => Err(format!("Skjald local API returned {code}: {body}")),
        }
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

    #[tool(description = "Get a single meeting's metadata by id.")]
    async fn get_meeting(
        &self,
        Parameters(MeetingIdParams { meeting_id }): Parameters<MeetingIdParams>,
    ) -> Result<String, String> {
        self.get(&format!("/meetings/{meeting_id}")).await
    }

    #[tool(description = "Get the transcript segments for a meeting.")]
    async fn get_meeting_transcript(
        &self,
        Parameters(TranscriptParams {
            meeting_id,
            limit,
            offset,
        }): Parameters<TranscriptParams>,
    ) -> Result<String, String> {
        self.get(&format!(
            "/meetings/{meeting_id}/transcript{}",
            page_query(limit, offset)
        ))
        .await
    }

    #[tool(description = "Get the generated summary for a meeting.")]
    async fn get_meeting_summary(
        &self,
        Parameters(MeetingIdParams { meeting_id }): Parameters<MeetingIdParams>,
    ) -> Result<String, String> {
        self.get(&format!("/meetings/{meeting_id}/summary")).await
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
