# Skjald Integrations: Webhooks & Local REST API

Skjald exposes two complementary ways for external tools to integrate with your local meeting
data. Both are configured from **Settings → Webhooks** and **Settings → Developer API** in the
app; there is no separate server process to run.

- **Outbound webhooks** — Skjald pushes a signed HTTP request to a URL you register whenever
  something happens (e.g. a transcription finishes).
- **Inbound local REST API** — a loopback-only HTTP server you can enable so local scripts and
  tools can pull meetings, transcripts, and summaries on demand.

Both are disabled by default and never expose anything beyond your own machine.

---

## Outbound webhooks

### Registering a webhook

In Settings → Webhooks, add an endpoint URL, an optional description, the event types you want
to receive, and a payload mode:

- `metadata_only` (default) — sends meeting id, title, segment count, and timestamps. No
  transcript text.
- `full_content` — also includes the transcript text. Only enable this for endpoints you trust;
  the content leaves your machine over the network.

Skjald generates a per-webhook signing secret, shown once in the UI. Use it to verify deliveries
(see below). It can be regenerated at any time from the webhook's menu.

### Events

| Event type | Fires when |
|---|---|
| `transcription.completed` | A meeting's transcript has finished saving |
| `test.ping` | Sent on demand via "Send test ping" in the UI |

### Request format

Each delivery is an HTTP `POST` with a JSON body and these headers:

| Header | Description |
|---|---|
| `X-Skjald-Event` | Event type, e.g. `transcription.completed` |
| `X-Skjald-Delivery-Id` | Unique id for this delivery attempt (stable across retries) |
| `X-Skjald-Timestamp` | Unix seconds when the request was signed |
| `X-Skjald-Signature` | `sha256=<hex hmac>` — see below |

### Verifying the signature

The signature is an HMAC-SHA256 of `"{timestamp}.{raw body}"`, keyed by your webhook's secret,
following the same convention as GitHub and Stripe:

```
signed_string = f"{timestamp}.{raw_body}"
expected = "sha256=" + hmac_sha256_hex(secret, signed_string)
```

Compare `expected` against the `X-Skjald-Signature` header using a constant-time comparison.
Also reject requests whose `X-Skjald-Timestamp` is more than a few minutes from your current
time, to mitigate replay of captured requests.

### Retries

If your endpoint is unreachable, times out, or responds with a 5xx or `429 Too Many Requests`
status, Skjald retries up to 4 more times (5 attempts total) at increasing delays: +1 minute,
+5 minutes, +30 minutes, +2 hours. After the final attempt fails, the delivery is marked
`failed` and can be retried manually from the delivery history view in Settings.

Any other 4xx response (e.g. `400`, `401`, `404`) is treated as a permanent rejection rather
than a transient failure — the delivery is marked `failed` immediately, without retrying, since
resending the same request to a misconfigured or rejecting endpoint won't change the outcome.

Delivery history (status, attempt count, response code, last error) is visible per-webhook in
the app and persists across restarts — pending deliveries resume automatically if the app is
closed and reopened mid-retry.

### Example payload — `transcription.completed`

```json
{
  "meeting_id": "meeting-...",
  "meeting_title": "Team Standup",
  "segment_count": 42,
  "folder_path": "/path/to/meeting",
  "created_at": "2026-07-15T12:00:00Z",
  "transcript_text": "... only present when payload_mode is full_content ..."
}
```

`folder_path`, `transcript_text` and the `speaker_name` of each speaker segment are only present
when `payload_mode` is `full_content`. In `metadata_only` they are left out.

---

## Inbound local REST API

### Enabling it

In Settings → Developer API, toggle it on. The first time you enable it, Skjald generates an
API key and shows it to you once — copy it somewhere safe, since it is stored only as a hash and
cannot be shown again. If you lose it, use "Regenerate key" to issue a new one.

The server binds to `127.0.0.1` only (default port `4757`, configurable in Settings) — it is
never reachable from another machine on your network.

### Authentication

Send the API key as a bearer token on every request:

```
Authorization: Bearer sk_local_...
```

Requests with a missing or invalid key receive `401 Unauthorized`. `GET /api/v1/health` is the
only unauthenticated route, for basic liveness checks.

### Rate limiting

The API allows up to 120 requests per 60 seconds. Excess requests receive `429 Too Many
Requests`. This exists to protect the local database from a misbehaving script, not to defend
against distributed abuse — the server isn't reachable from outside your machine in the first
place.

### Endpoints

All endpoints are read-only.

| Method | Path | Description |
|---|---|---|
| `GET` | `/api/v1/health` | Liveness check (unauthenticated) |
| `GET` | `/api/v1/meetings?limit=&offset=` | Paginated list of meetings (default `limit=50`, `offset=0`) |
| `GET` | `/api/v1/meetings/:id` | A single meeting's metadata |
| `GET` | `/api/v1/meetings/:id/transcript?limit=&offset=` | Paginated transcript segments for a meeting |
| `GET` | `/api/v1/meetings/:id/summary` | The generated summary for a meeting |

`:id` routes return `404` if the meeting doesn't exist.

### Example

```bash
curl -H "Authorization: Bearer sk_local_xxxxxxxx" \
  http://127.0.0.1:4757/api/v1/meetings?limit=10
```

```json
{
  "meetings": [
    {
      "id": "meeting-...",
      "title": "Team Standup",
      "created_at": "2026-07-15T12:00:00Z",
      "updated_at": "2026-07-15T12:05:00Z",
      "folder_path": "/path/to/meeting"
    }
  ],
  "total": 1
}
```

### Design notes

Webhook configuration and app settings can only be changed through the Tauri app itself — the
local REST API cannot create, update, or delete anything. A leaked local API key can only leak
meeting data outward; it can never redirect where webhooks are sent or change what the app does.

---

## MCP server

Skjald also ships a minimal [MCP](https://modelcontextprotocol.io) server, `skjald-mcp`, so MCP
clients (e.g. Claude Desktop, Claude Code) can read your meetings, transcripts, and summaries as
tools. It is a thin stdio proxy over the local REST API above — it holds no database connection
of its own, and offers exactly the same read-only surface, nothing more.

### Prerequisites

Enable Local API in Settings → Developer API and copy the generated key, exactly as described
above — the MCP server authenticates against the same local REST API with the same key.

### Building

From `frontend/src-tauri`:

```bash
cargo build --release --bin skjald-mcp
```

This produces `target/release/skjald-mcp` (`skjald-mcp.exe` on Windows).

### Configuring an MCP client

Point your MCP client at the built binary, and pass the API key via environment variable. For
example, in Claude Desktop's `claude_desktop_config.json`:

```json
{
  "mcpServers": {
    "skjald": {
      "command": "/ABSOLUTE/PATH/TO/target/release/skjald-mcp",
      "env": {
        "SKJALD_API_KEY": "sk_local_...",
        "SKJALD_API_BASE_URL": "http://127.0.0.1:4757/api/v1"
      }
    }
  }
}
```

`SKJALD_API_KEY` is required. `SKJALD_API_BASE_URL` is optional and only needed if you changed
the local API's port in Settings — it defaults to `http://127.0.0.1:4757/api/v1`.

### Tools

| Tool | Purpose | Parameters |
|---|---|---|
| `check_connection` | Liveness check for the local API | — |
| `list_meetings` | Paginated list of meetings, newest first | `limit`, `offset` (both optional) |
| `get_meeting` | A meeting's metadata, plus summary and/or transcript on request | `meeting_id`, `include`, `limit`, `offset` |

`get_meeting` always returns metadata under a `meeting` key. `include` is an array of extra
parts to add: `"summary"` and/or `"transcript"` (defaults to `["summary"]`). `limit`/`offset`
only apply when `"transcript"` is included, paginating its segments the same way
`GET /meetings/:id/transcript` does (default 50, capped at 200 per call regardless of what's
requested).

```json
{
  "meeting": { "id": "...", "title": "...", "created_at": "...", "updated_at": "...", "folder_path": "..." },
  "summary": { "status": "completed", "result": "...", ... } | null,
  "transcript": { "transcripts": [ ... ], "total": 42 }
}
```

`summary`/`transcript` keys are only present if requested via `include`. A meeting that exists
but has no summary generated yet returns `summary: null` rather than an error -- the REST
endpoint's `404` in that case is only distinguishable from "meeting not found" once the
meeting's own metadata has already been confirmed to exist, which `get_meeting` does for you.
An unknown `meeting_id` still returns a "Meeting not found" tool error.
