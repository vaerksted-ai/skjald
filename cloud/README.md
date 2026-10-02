# Skjald Cloud

Optional transcription and outcome service for the Skjald app (ADR-S1 in Maskin's
"Skjald - Architecture & Decisions"). Local processing stays the default; the app uses this only
when the person has the cloud plan and picks Cloud for a meeting. **This is not the archived
`backend/`.** It shares no code with it.

Hono + Zod OpenAPI, Postgres job table, ffmpeg, OpenRouter (speech-to-text, then a chat model for the outcome).

## Contract

Mirrors `frontend/src-tauri/src/cloud_processing.rs`. Change both together. `Authorization: Bearer <install token or static key>` on everything under `/v1` except `POST /v1/installs`. Accounts, entitlement and quota are specified in [docs/contract-v2.md](docs/contract-v2.md), the source of truth.

| | |
|---|---|
| `POST /v1/jobs` | multipart: `audio` (file) + `metadata` (JSON: `language`, `vocabulary`, `markersMs`, `source`, optional `summaryLanguage`) -> `202 {jobId}` |
| `GET /v1/jobs/{id}` | `{status: queued\|transcribing\|writing\|done\|failed, transcribedUntil}` (seconds, contiguous prefix) |
| `GET /v1/jobs/{id}/result` | `{transcript: [{start,end,speaker,text}], outcome: {summary, decisions[], actions[]}}`; `409` until done |
| `DELETE /v1/jobs/{id}` | removes the job and any audio |
| `POST /v1/installs`, `GET /v1/me`, `PUT /v1/entitlements/apple`, `DELETE /v1/installs/me` | contract v2, see docs/contract-v2.md |

`/openapi.json` documents the three JSON routes; `/health` is unauthenticated.

## How a job runs

Upload streams to disk -> ffmpeg re-encodes to 16 kHz mono MP3 and cuts ~5 min chunks with 2 s overlap
(each chunk ~1.2 MB, far below OpenRouter's 25 MB cap and quick enough for its 60 s timeout; cuts go in the longest silence in the last 20% of a chunk, because a cut mid-sentence makes both chunks transcribe it, differently) ->
chunks go to OpenRouter in parallel -> times are shifted onto the recording's clock and overlaps are
de-duplicated (`src/stitch.ts`: a line starting inside the next chunk is dropped, and a repeated head is trimmed by words) -> **the audio is deleted** -> the outcome is written from the transcript.
Results are kept `RESULT_TTL_HOURS` (24) for pickup, then swept. The app should `DELETE` as soon as it has stored the result.

Cost per job (`usage.cost`, transcription + outcome) is in `jobs.cost_usd` and the `job_done` log line.

## Models by language

`TRANSCRIBE_ROUTES` (JSON, see `src/routes.ts`) maps an ISO 639-1 code to its own model; anything unlisted uses
`TRANSCRIBE_MODEL` on OpenRouter. A route is OpenRouter or any OpenAI-compatible `/audio/transcriptions`
server (`provider: "openai-compatible"`, `baseUrl`, key read from the env var named in `apiKeyEnv`), with its own
`chunkSeconds` / `overlapSeconds` (some models cannot take 5 minutes), optional `costPerHourUsd` for servers that
report no cost, and an optional `outcomeModel` for the write-up in that language.

```json
{"da": {"provider": "openai-compatible", "baseUrl": "https://asr.internal/v1", "model": "hviske-v5-tiny",
        "apiKeyEnv": "DA_ASR_KEY", "chunkSeconds": 30, "overlapSeconds": 2, "costPerHourUsd": 0.36}}
```

The app sends `language: "auto"`, so when any language has a route the service detects the language from a 30 s
clip (taken a minute in) on the default model, picks the route, and chunks to that route's size. A specialised route that
errors falls back to the default model chunk by chunk (`route_fallback` in the log). The chosen language and model are
stored on the job (`jobs.language`, `jobs.model`) and logged in `job_done`.

**Do not route Danish to hviske in production yet.** `syvai/hviske-*` is gated on Hugging Face and licensed
CC BY-NC 4.0 (non-commercial); a paid plan needs syv.ai's permission first. The routing is built and tested with a
fake server; no hviske server is set up, and nothing here serves the model. Models without timestamps return one line
per chunk, which is fine for 30 s chunks.

## Run

```bash
pnpm install
cp .env.example .env            # fill in keys
docker compose up --build       # or: pnpm dev, with DATABASE_URL pointing at any Postgres and ffmpeg on PATH
pnpm test                       # unit + end-to-end (embedded Postgres, real ffmpeg, OpenRouter faked)
node scripts/dev-db.mjs &       # a throwaway Postgres on :54340 when Docker is not available
```

## Not built / not verified

- **Verified 2026-10-01 against real OpenRouter** (`openai/whisper-large-v3-turbo`, `openai/whisper-large-v3`, the default outcome model): the response carries `segments`, `usage.cost` and an ISO `language` code; language detection routes `da` correctly; a 48 s Danish file with pauses came back with every sentence once across a chunk join, correct owners in the outcome, and the Rust client (`cloud_client::live_service_round_trip`, `--ignored`) round-trips it. Transcription costs about $0.012 per audio hour; a short job's total was under $0.01, mostly the outcome model.
- **Not verified:** a real meeting (30 to 60 minutes, several speakers, 5 minute chunks) for accuracy against local Whisper and join quality, and the Docker image (built nowhere yet). The test audio was synthetic speech.
- Accounts are anonymous installs (no person, no email). Static keys (`API_KEYS`) still work and bypass plan, quota and per-install rate limits.
- **Apple receipt verification is unverified against a real transaction**; tests inject a fake verifier. See "Testing Apple verification" in docs/contract-v2.md.
- Rate limits live in Postgres (`rate_events`); check-then-insert is not atomic, so a parallel burst can slightly overshoot.
- No speaker labels, no live transcription, no EU-only provider pinning (OpenRouter cannot pin).
- A crash mid-job requeues it only if its audio survives; a crash while writing the outcome fails the job.
- The Rust client exists (`frontend/src-tauri/src/cloud_client.rs`, tested against a mock of this contract, not against this service). It is not wired into the app: `BACKEND_AVAILABLE` is still false, and nothing yet supplies the service URL or an account token, calls `run_to_completion`, or stores the result.
- Single worker loop per process; scale by running more instances (`FOR UPDATE SKIP LOCKED`).
