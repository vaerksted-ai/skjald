# Draft update: "Skjald - Architecture & Decisions" (ADR-S1)

DRAFT FILE ONLY. Not posted to Maskin. Facts as of 2026-10-01, read from `cloud/README.md`,
`cloud/docs/contract-v2.md`, `cloud/src` and CLAUDE.md. Legal statements are **pending legal sign-off**.

## Corrections to the current doc

- **"Docker images already ship in the repo" is false.** The old `backend/` (Python/FastAPI, Docker,
  whisper-server) is archived and unsupported and must not be revived. The supported product is the Tauri
  app with a Rust core. The only Docker file for the new service is `cloud/Dockerfile` +
  `cloud/docker-compose.yml`, and **that image has not been built anywhere yet**.
- The doc describes only the first slice. The sections below replace it.

## Decision (ADR-S1, unchanged in spirit)

Local processing is and stays the default. Cloud is an **optional** mode, only for people on the paid
plan, chosen per meeting or in Settings. Free stays free and unlimited on the device. The app never
uploads audio unless Cloud is chosen.

## What exists

- **Service** (`cloud/`, Hono + Zod OpenAPI, Postgres, ffmpeg): `POST /v1/jobs` (multipart audio +
  metadata), `GET /v1/jobs/{id}`, `GET /v1/jobs/{id}/result`, `DELETE /v1/jobs/{id}`. Audio is re-encoded to
  16 kHz mono MP3 and cut into about 5 minute chunks with 2 s overlap at the quietest point, sent to
  OpenRouter speech-to-text in parallel, stitched and de-duplicated, then the **audio is deleted**, then
  the outcome is written by an OpenRouter chat model. Results are kept 24 h and swept.
- **Contract v2** (`cloud/docs/contract-v2.md`): install tokens (`POST /v1/installs`, per-IP limited),
  StoreKit 2 entitlement binding (`PUT /v1/entitlements/apple`, JWS verified against Apple's roots, one
  subscription per install), `GET /v1/me` (plan, usage, trial), quotas (30 min trial, 36000 s per period),
  daily spend kill switch, rate limits, `DELETE /v1/installs/me` (erases the install, usage, entitlement
  binding and jobs). `GET /metrics` on a separate localhost listener.
- **Per-language routing** (`TRANSCRIBE_ROUTES`): a language can use its own model or an OpenAI-compatible
  server; unlisted languages use the default. Built and tested against a fake server.
- **Rust client** (`frontend/src-tauri/src/cloud_client.rs`) and `cloud_processing.rs` (preference and
  contract). In-app privacy copy follows the processing record's `processOn` and is correct for cloud.
- **Purchase plumbing**: StoreKit 2 in the iOS app (`ENABLE_SKJALD_CLOUD` flag, off).

## Verified

- Against **real OpenRouter** (2026-10-01): `openai/whisper-large-v3-turbo`, `openai/whisper-large-v3` and
  the default outcome model; response shape, `usage.cost`, language detection routing `da`; a 48 s Danish
  file round-trips through the Rust client with every sentence once across a chunk join. About $0.012 per
  audio hour for transcription; a short job under $0.01, mostly the outcome model.
- Service tests (`pnpm test`): unit and end-to-end with embedded Postgres, real ffmpeg, OpenRouter faked.

## Not built / not verified

- A **real meeting** (30 to 60 minutes, several speakers, 5 minute chunks): accuracy against local
  Whisper and join quality. The test audio was synthetic speech.
- The **Docker image**; any deployment; the host and its region, logging and backups are undecided.
- The **app wiring**: unless done by the time you read this, `BACKEND_AVAILABLE` is false, so nothing in
  the app uploads. Check `cloud_processing.rs` before quoting this line.
- Real **App Store / sandbox purchase** against the service; Personal Team behaviour; App Store Connect
  product setup (owner task).
- No speaker labels, no live transcription, **no EU-only provider pinning** (OpenRouter cannot pin).
- **Sync between devices and a "larger model"**, which the marketing site still lists as Cloud benefits:
  not built, no backend for them.
- The Danish model **hviske** is CC BY-NC 4.0 and gated: **not used**; do not route Danish to it in
  production without syv.ai's permission.
- A crash while writing the outcome fails the job; a crash mid-job requeues only if audio survives.
- Job metadata retention: the code deletes the whole job row at 24 h; contract-v2 says metadata is kept.
  To reconcile.

## Privacy position (to state truthfully)

- Local by default; nothing leaves unless the person has the plan **and** chooses Cloud.
- In cloud mode: audio uploaded to the service, sent in chunks to OpenRouter, which may route to upstream
  providers; not EU-only; audio deleted when transcription ends; results 24 h; the app does not encrypt
  its SQLite data and keeps the service token unencrypted in its settings table.
- Open questions (GDPR roles, DPA with OpenRouter, transfers, consent in strict regions, App Store label)
  are listed in `docs/CLOUD_PRIVACY.md`, all pending legal sign-off.
