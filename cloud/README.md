# Skjald Cloud

Optional transcription and outcome service for the Skjald app (ADR-S1 in Maskin's
"Skjald - Architecture & Decisions"). Local processing stays the default; the app uses this only
when the person has the cloud plan and picks Cloud for a meeting. 

Hono + Zod OpenAPI, Postgres job table, ffmpeg, OpenRouter (speech-to-text, then a chat model for the outcome).

## Contract

Mirrors `frontend/src-tauri/src/cloud_processing.rs`. Change both together. `Authorization: Bearer <install token or static key>` on everything under `/v1` except `POST /v1/installs`. Accounts, tiers in words and subscriptions are specified in [docs/contract-v3.md](docs/contract-v3.md), the source of truth.

| | |
|---|---|
| `POST /v1/jobs` | multipart: `audio` (file) + `metadata` (JSON: `language`, `vocabulary`, `markersMs`, `source`, optional `summaryLanguage`) -> `202 {jobId}` |
| `GET /v1/jobs/{id}` | `{status: queued\|transcribing\|writing\|done\|failed\|cancelled, transcribedUntil}` (seconds, contiguous prefix) |
| `GET /v1/jobs/{id}/result` | `{transcript: [{start,end,speaker,text}], outcome: {summary, decisions[], actions[]}}`; `409` until done (or failed, or cancelled); `410` once the content was deleted |
| `DELETE /v1/jobs/{id}` | queued: cancelled at once; running: cancelled at the next chunk boundary (in-flight provider calls and the diarizer are aborted), audio deleted, no words counted; finished: transcript, outcome, speakers and audio are deleted and the row stays as the usage ledger. `204` for all |
| `POST /v1/auth/apple`, `/v1/auth/email/start`, `/v1/auth/email/verify`, `/v1/auth/dev`, `/v1/auth/logout`, `DELETE /v1/accounts/me` | accounts and sessions, contract v3 (see "Accounts and sign-in" below). `POST /v1/installs` is gone. |
| `GET /v1/me`, `PUT /v1/entitlements/apple` | contract v2/v3, see docs/contract-v3.md |
| `POST /v1/outcomes`, `PUT/DELETE /v1/devices/push` | contract v3: outcomes without audio (`OUTCOME_REWRITES_PER_DAY`=20, `MAX_OUTCOME_WORDS`=60000), APNs push (`APNS_KEY_P8`, `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_TOPIC`=skjald.vaerksted.ai; unset key: push off) |
| `DELETE /v1/accounts/me` (Apple revoke) | `APPLE_SIGNIN_KEY_P8` (PEM or path), `APPLE_SIGNIN_KEY_ID`, `APPLE_TEAM_ID`, `TOKEN_ENCRYPTION_KEY` (32 bytes, hex or base64; encrypts the stored Apple refresh token). `POST /v1/auth/apple` exchanges the optional `authorizationCode`; deletion revokes it first (best effort). Any unset: nothing is stored or revoked |

`/openapi.json` documents the three JSON routes; `/health` is unauthenticated.

## How a job runs

Upload streams to disk -> ffmpeg re-encodes to 16 kHz mono MP3 and cuts ~5 min chunks with 2 s overlap
(each chunk ~1.2 MB, far below OpenRouter's 25 MB cap and quick enough for its 60 s timeout; cuts go in the longest silence in the last 20% of a chunk, because a cut mid-sentence makes both chunks transcribe it, differently) ->
chunks go to OpenRouter in parallel -> times are shifted onto the recording's clock and overlaps are
de-duplicated (`src/stitch.ts`: a line starting inside the next chunk is dropped, and a repeated head is trimmed by words) -> **the audio is deleted** -> the outcome is written from the transcript.
Results are kept `RESULT_TTL_HOURS` (24) for pickup; then the **content** (transcript, outcome, speakers, the request's vocabulary and markers, the audio path) is deleted and `content_purged_at` set. The row stays as the usage ledger (`id, account_id, status, audio_seconds, words, cost_usd, model, language, created_at, finished_at`) for `LEDGER_RETENTION_MONTHS` (13), then is deleted; account deletion removes it at once. The app should `DELETE` as soon as it has stored the result.

### Runtime

| Variable | Default | |
|---|---|---|
| `WORKER_CONCURRENCY` | 3 | jobs at once per instance (one claim loop, never above it) |
| `OPENROUTER_CONCURRENCY` | 6 | provider calls in flight across all jobs of the instance |
| `INSTANCE_ID` | random per process | names the instance in `jobs.locked_by`. **Set a stable one per replica** |
| `LEASE_SECONDS` | 60 | heartbeat every `LEASE_SECONDS/3` |
| `ORPHAN_FAIL_AFTER_MINUTES` | 30 | a running job whose owner is silent this long fails as `instance_lost` |
| `LEDGER_RETENTION_MONTHS` | 13 | |
| `MIN_CLIENT_VERSIONS`, `REQUIRE_CLIENT_HEADER` | `{}`, 0 | `X-Skjald-Client: <platform>/<version>`; below the minimum: `426 {code:"upgrade_required", minVersion, platform}`. Every response carries `X-Skjald-Api: 3` |

A job belongs to the instance that received its upload (`locked_by` is set at insert, the audio is on that instance's disk); only that instance claims it. On start an instance requeues just its own jobs left `transcribing` whose audio survives (and fails its own `writing` ones); it never touches another instance's. The sweep (every `SWEEP_INTERVAL_SECONDS`, 60) purges expired content, old ledger rows, orphaned jobs and leftover audio directories. A cancel served by another instance reaches the owner through `jobs.cancel_requested` at its next heartbeat.

Cost per job (`usage.cost`, transcription + outcome) is in `jobs.cost_usd` and the `job_done` log line.

## Speaker diarization

Every job (unless `diarize:false` in its metadata) is also run through sherpa-onnx offline speaker diarization with **the
models the app uses** (pyannote segmentation 3.0, NeMo `nemo_en_titanet_small`) and the app's clustering
parameters and post-processing (`src/diarize-core.ts` is a port of `diarization.rs` / `voiceprint.rs`), so a speaker's
embedding can be compared with the voice prints stored on the device. `GET /v1/jobs/{id}/result` returns
`transcript[].speaker` (`S1`, `S2`... by first appearance, `null` when not diarized) and `speakers: [{id, seconds,
embedding, embeddingModel}]` (L2-normalised; `[]` for a voice with under 1.5 s of speech). The device matches embeddings
with its own voice prints (cosine >= 0.75, as the app does): voice prints never leave the device.

- Runtime: `sherpa-onnx-node` (prebuilt binaries for darwin-x64/arm64 and linux-x64/arm64), run in a **child process**
  (`src/diarize-worker.ts`), so it never blocks the API, a cancelled job kills it, and a native crash cannot take the service down.
  The audio is decoded by ffmpeg to 16 kHz mono float.
- Models: `pnpm fetch-models` downloads them into `MODELS_DIR` (default `./models`, git-ignored) and verifies pinned sha256 values; the Docker image does it at build time.
  Without the files the service stays ready, `/ready` shows `diarization.available: false`, and jobs finish without speakers (`diarize_unavailable` is logged once).
- Env: `DIARIZE_ENABLED` (1), `DIARIZE_CONCURRENCY` (1: runs at once per process), `DIARIZE_MAX_SECONDS` (14400: longer audio is skipped), `DIARIZE_WINDOW_SECONDS` (1200: audio diarized at once),
  `MODELS_DIR`, `DIARIZE_THREADS` (1, ONNX threads per run), `DIARIZE_EMBED_MAX_SECONDS` (600: speech per speaker used for the embedding).
- Measured (2018 Intel Mac, one ONNX thread, a 611 s two-voice synthetic file): 313 s CPU time, i.e. real-time factor about 0.5 on an unloaded core (730 s wall on that heavily loaded machine), peak RSS 1.1 GB (footprint 0.9 GB). The audio is diarized in windows of `DIARIZE_WINDOW_SECONDS`, so memory follows the window and not the recording.
- Measured on linux (one ONNX thread, a 4 speaker file repeated): real-time factor about 0.12, peak RSS 1.1 GB for 36 minutes and 1.2 GB for 2 hours (see docs/DEPLOY.md).
- Metric `skjald_diarize_seconds`; failures log `diarize_failed` and never fail the job.

## Models by language

`TRANSCRIBE_ROUTES` (JSON, see `src/routes.ts`) maps an ISO 639-1 code to its own model; anything unlisted uses
`TRANSCRIBE_MODEL` on OpenRouter. A route is OpenRouter or any OpenAI-compatible `/audio/transcriptions`
server (`provider: "openai-compatible"`, `baseUrl`, key read from the env var named in `apiKeyEnv`), with its own
`chunkSeconds` / `overlapSeconds` (some models cannot take 5 minutes), optional `costPerHourUsd` for servers that
report no cost, and an optional `outcomeModel` for the write-up in that language.

A third kind, `provider: "azure-speech"`, sends the chunk to Azure Speech fast transcription (`MAI-Transcribe-2.5` or
`MAI-Transcribe-2`, api-version 2025-10-15) on a resource we create ourselves. Its `baseUrl` is the resource address
(`https://<name>.cognitiveservices.azure.com`), so the audio is processed in the region of that resource: create it in
`westeurope`, `northeurope` or `swedencentral` for EU only processing. The key is read from `apiKeyEnv` and sent as
`Ocp-Apim-Subscription-Key`. Azure reports no cost, so set `costPerHourUsd`. Use the `default` key to move every language:

```json
{"default": {"provider": "azure-speech", "baseUrl": "https://skjald-eu.cognitiveservices.azure.com",
             "model": "MAI-Transcribe-2.5", "apiKeyEnv": "AZURE_SPEECH_KEY", "costPerHourUsd": 0.1}}
```

```json
{"da": {"provider": "openai-compatible", "baseUrl": "https://asr.internal/v1", "model": "hviske-v5-tiny",
        "apiKeyEnv": "DA_ASR_KEY", "chunkSeconds": 30, "overlapSeconds": 2, "costPerHourUsd": 0.36}}
```

The app sends `language: "auto"`, so when any language has a route the service detects the language from a 30 s
clip (taken a minute in) on the default model, picks the route, and chunks to that route's size. A specialised route that
errors falls back to the default model chunk by chunk (`route_fallback` in the log). The chosen language and model are
stored on the job (`jobs.language`, `jobs.model`) and logged in `job_done`.

**Do not route Danish to hviske in production yet.** `syvai/hviske-*` is gated on Hugging Face and licensed
CC BY-NC 4.0 (non-commercial); the weights are cleared by syv.ai for named design partners, not for general subscribers. Nothing here serves the model by default.
There are two separate things, both off:

- the `TRANSCRIBE_ROUTES` entry above, for an OpenAI-compatible server somebody else runs (tested against a fake one);
- **hviske on our own host** (`src/hviske.ts`, `hviske-worker/`, DEPLOY.md "Danish transcription on our own host"): Danish chunks are
  transcribed by the model in a small Rust worker (skjald-core's `HviskeModel`) instead of OpenRouter. **LICENCE: design partners only**
  (named accounts on the allow list; everyone else, paying or not, keeps the provider). Dormant: `HVISKE_CLOUD_ENABLED=0` by default everywhere, plus `HVISKE_CLOUD_ALLOWED_ACCOUNTS` (empty means
  nobody) and a mounted `HVISKE_WEIGHTS_DIR`. If the engine errors, the chunk goes to the general provider and the job's result says so
  (`transcription.engine`, contract-v3.md).

Models without timestamps return one line per chunk, which is fine for 30 s chunks.

## Write-up in the EU (Bedrock)

The write-up (chat) call goes to OpenRouter unless `OUTCOME_BEDROCK_MODEL_ID` is set. Set it to an EU inference profile
(`eu.anthropic.claude-sonnet-5-5`) and the call goes to AWS Bedrock (Converse API) at `bedrock-runtime.<BEDROCK_REGION>.amazonaws.com`
with `BEDROCK_API_KEY` as bearer token, and never falls back to OpenRouter. The `global.` profile and non-EU regions are refused at
startup. The EU profile keeps the request inside the EU but may serve it from any EU region it lists, so this is EU only, not Germany
only. Bedrock reports no cost: set `BEDROCK_PRICE_IN_PER_MTOK_USD` and `BEDROCK_PRICE_OUT_PER_MTOK_USD`. A route's `outcomeModel`
(an OpenRouter name) is ignored while it is on. Before switching live, compare the two models on a Danish transcript with
`pnpm exec tsx scripts/outcome-compare.ts <transcript> <profile A> <profile B> da`.

## Run

```bash
pnpm install
cp .env.example .env            # fill in keys
docker compose up --build       # or: pnpm dev, with DATABASE_URL pointing at any Postgres and ffmpeg on PATH
pnpm test                       # unit + end-to-end (embedded Postgres, real ffmpeg, OpenRouter faked)
node scripts/dev-db.mjs &       # a throwaway Postgres on :54340 when Docker is not available
```

## Accounts and sign-in

A person signs in with Apple or with an emailed code and gets an opaque 32-byte session token (base64url, stored only as a SHA-256, valid `SESSION_DAYS` = 90, sliding: renewed at most hourly while used). Send it as `Authorization: Bearer <token>`. A job is owned by the account (`jobs.account_id`, `app_id = account:<id>`); a job made with a static key keeps its `app_id` scoping.

| Env | Default | |
|---|---|---|
| `APPLE_BUNDLE_ID` | `skjald.vaerksted.ai` | the `aud` an Apple identity token must carry: the app's bundle id |
| `RESEND_API_KEY` | unset | Resend API key. Unset: no mail is sent (with `DEV_LOGIN=1` the code is printed to the log instead) |
| `MAIL_FROM` | `Skjald <login@example.com>` | sender; its domain must be verified in Resend |
| `DEV_LOGIN` | `0` | `1` enables `POST /v1/auth/dev`; ignored (404) when `NODE_ENV=production` |
| `NODE_ENV` | `development` | set `production` in production |
| `SESSION_DAYS` | `90` | session lifetime, sliding |
| `EMAIL_CODE_TTL_SECONDS` / `EMAIL_CODE_MAX_ATTEMPTS` | `600` / `5` | one-time code lifetime and wrong guesses before it is burned |
| `EMAIL_STARTS_PER_ADDRESS_HOUR` / `EMAIL_STARTS_PER_IP_HOUR` / `EMAIL_VERIFIES_PER_IP_HOUR` | `5` / `20` / `60` | over the per-address limit the answer is still 202 and nothing is sent; over a per-IP limit it is 429 |
| `IP_HASH_SALT` | `skjald-cloud` | also keys the stored code hash: set it in production |

**One person, one account.** Apple and email sign-ins with the same address are the same account: an Apple sign-in links to an existing account by email only when Apple says the address is verified (`email_verified`) and that account has no Apple ID yet; an address already held by an account tied to another Apple ID is never taken over. **Limitation:** if the person chose "Hide My Email", Apple provides a `@privaterelay.appleid.com` address that matches no other account, so that person gets a separate account from an email-code one. Account deletion removes sessions, jobs and their audio on disk, and (by `ON DELETE CASCADE`) every table that references `accounts(id)`. It does **not** revoke the Sign in with Apple grant at Apple (that needs Apple's REST revoke endpoint with a client secret; not built).

**Logging in locally (testers).** Start the service with `DEV_LOGIN=1` (and not `NODE_ENV=production`), then:

```bash
curl -s localhost:8787/v1/auth/dev -H 'content-type: application/json' -d '{"email":"me@example.com"}'
# {"token":"...","account":{"id":"...","email":"me@example.com","appAccountToken":"..."}}
curl -s localhost:8787/v1/jobs/00000000-0000-4000-8000-000000000000 -H "Authorization: Bearer $TOKEN"   # 404 = authenticated
```

Without `DEV_LOGIN`, the email flow works locally too: `DEV_LOGIN=1` with no `RESEND_API_KEY` prints the code to the service log (`dev_login_code`).

**Production set-up the owner must do.**
1. Apple Developer: the App ID `skjald.vaerksted.ai` needs the **Sign in with Apple** and **Push Notifications** capabilities (Identifiers > App IDs), and the iOS entitlement `com.apple.developer.applesignin` in the app. A native app needs no Services ID or key; the identity token's `aud` is the bundle id. (A Services ID plus a client secret is needed only for sign-in on the web or for revoking tokens on account deletion.)
2. Resend: create an account, add and verify the sending domain (the DNS records Resend shows: SPF, DKIM, optionally DMARC), create an API key with sending access, set `RESEND_API_KEY` and `MAIL_FROM` (an address on that domain).
3. Set `NODE_ENV=production`, leave `DEV_LOGIN` unset, set `IP_HASH_SALT` to a random value, `TRUST_PROXY=true` behind the proxy.

## Plans, usage and subscriptions

Usage is counted in **words** ([docs/contract-v3.md](docs/contract-v3.md)). An account has a trial (once, never reset) or a subscription whose **tier** gives it words per period. The tiers are rows of the `tiers` table (`trial` 10,000, `entry` 18,000 (Minimum, 19 kr), `personal` 70,000 (Standard, 49 kr, formerly Personal Cloud), `business` 170,000 (Business, 119 kr), `pro` 1,000,000: **placeholders**, change them with an `UPDATE`; nothing is cached; these are the numbers after migration 206 in `src/migrations/billing.ts`; enterprise is invoiced outside the app). `GET /v1/me` shows the tier, the subscription, words used and the trial words left.

- **At submit** (`POST /v1/jobs`) the service reserves `audio minutes x WORDS_PER_AUDIO_MINUTE` words and refuses with `402 {code: "no_plan" | "quota_exceeded", tier?, resetsAt?}` when the estimate does not fit in *limit - words used - reservations of jobs in flight*. After the real duration is probed the worker checks again with the real figure.
- **At `done`** the real word count (whitespace words; characters / 2 for zh, ja, th, ko by the job's language) replaces the reservation and is written to `usage_words`; a failed or cancelled job costs nothing. A job admitted on its estimate may end above the limit (one job may overshoot by its own size); the next one is refused. `usage_words` is separate from `jobs` so deleting a job or the retention purge never hands words back; the `usage_ledger` view shows the per-job ledger.
- **Periods** are the subscription's own: monthly from its original purchase date (not the calendar month). Trial words are never reset. Static `API_KEYS` bypass all of this.
- **Subscriptions** come from Apple. `PUT /v1/entitlements/apple` binds a verified transaction to the signed-in account (409 if another account owns it or the transaction's `appAccountToken` is another account's; 422 for an invalid, other-app or unlisted product). `POST /v1/apple/notifications` (App Store Server Notifications V2, public, signature-verified, idempotent by `notificationUUID`) keeps the state current: renewals, failed renewals (grace, billing retry), expiry, refunds and revokes (end the plan at once), renewal-status and plan changes (an upgrade is effective now, a downgrade at the next renewal). A notification for an account that has not registered yet is stored unattached and attached when the app registers the transaction. Notifications older than one already applied are ignored. Sandbox and production are read from each transaction.

| Variable | Default | |
|---|---|---|
| `APPLE_PRODUCT_TIERS` | `{}` | JSON `{"<product id>":"personal"}`: which tier a product buys. A product not listed is refused. |
| `TRIAL_WORDS` | the `trial` tier (27,000 words, 3 hours) | Size of the one-off trial, once per Sign in with Apple account; email-code and Google accounts get none. When set, it applies to every account. **Internal testers: `TRIAL_WORDS=1000000` gives a long trial.** |
| `WORDS_PER_AUDIO_MINUTE` | `150` | The estimate reserved at submit. |

(`TRIAL_SECONDS` and `PLAN_SECONDS_PER_PERIOD` are gone. The Apple variables of v2 are unchanged: `APPLE_ROOT_CERTS_DIR`, `APPLE_BUNDLE_ID`, `APPLE_APP_ID`, `APPLE_ALLOW_SANDBOX`, `APPLE_ONLINE_CHECKS`; `APPLE_PRODUCT_IDS` is replaced by `APPLE_PRODUCT_TIERS`.)

### Testing Apple verification (NOT yet done: the tests inject a fake verifier)

Everything above is tested with a fake `AppleVerifier`; **the real `SignedDataVerifier` path (transactions and notifications) has never run against Apple-signed data.** To do it:

1. App Store Connect: create the subscription group and the products (one per tier you sell), and a Sandbox Apple Account (Users and Access > Sandbox). Set `APPLE_PRODUCT_TIERS` to `{"3002":"personal","3003":"business","3004":"entry"}` (Standard, Business and Minimum: the product ids in App Store Connect, equal to the native app's `SkjaldTier.productID`; **3004 is an assumed id** until App Store Connect confirms it).
2. Download Apple's root certificates (Apple Root CA G3 and the others, https://www.apple.com/certificateauthority/) as `.cer` into a directory; set `APPLE_ROOT_CERTS_DIR`, `APPLE_BUNDLE_ID=skjald.vaerksted.ai`, `APPLE_ALLOW_SANDBOX=true` (and `APPLE_APP_ID` for production). Run the service where Apple and the phone can reach it over HTTPS (a tunnel is fine for sandbox).
3. App Store Connect > the app > App Information > App Store Server Notifications: set the **Sandbox Server URL** (and later the Production one) to `https://<host>/v1/apple/notifications`, version 2.
4. Build the app with a paid team and `NEXT_PUBLIC_SKJALD_CLOUD=1`, sign in (Settings > Developer > Sandbox Apple Account on the phone), and buy: the app must pass `appAccountToken` = the account's `appAccountToken` (from `GET /v1/me`). Expect `PUT /v1/entitlements/apple` to answer `200` with the tier, `GET /v1/me` to show it, and a `SUBSCRIBED` row in `apple_notifications` (`select type, subtype, received_at from apple_notifications order by received_at`). The sandbox renews every few minutes (up to 6 times): expect `DID_RENEW` rows, then `EXPIRED`. Cancel in Settings > Subscriptions to see `DID_CHANGE_RENEWAL_STATUS`.
5. To send a test notification without buying: App Store Connect > Users and Access > Integrations > In-App Purchase (or the App Store Server API) > "Request a Test Notification" (`POST https://api.storekit-sandbox.itunes.apple.com/inApps/v1/notifications/test` with an App Store Connect API JWT); Apple posts a `TEST` notification to the sandbox URL. Expect `200` and a `TEST` row. `GET /inApps/v1/notifications/history` shows what Apple sent and whether the server answered 200.
6. Failures: `422` on PUT or `400` on the notification URL means the signature did not verify (the verifier deliberately logs nothing about why): usual causes are a wrong root-cert directory, a production transaction without `APPLE_APP_ID`, or a sandbox transaction with `APPLE_ALLOW_SANDBOX=false`. A `422` can also be a product id missing from `APPLE_PRODUCT_TIERS`. Refunds cannot be provoked in the sandbox, so refund and revoke are verified only against the fake verifier.

## Not built / not verified

- **Verified 2026-10-01 against real OpenRouter** (`openai/whisper-large-v3-turbo`, `openai/whisper-large-v3`, the default outcome model): the response carries `segments`, `usage.cost` and an ISO `language` code; language detection routes `da` correctly; a 48 s Danish file with pauses came back with every sentence once across a chunk join, correct owners in the outcome, and the Rust client (`cloud_client::live_service_round_trip`, `--ignored`) round-trips it. Transcription costs about $0.012 per audio hour; a short job's total was under $0.01, mostly the outcome model.
- **Not verified:** a real meeting (30 to 60 minutes, several speakers, 5 minute chunks) for accuracy against local Whisper and join quality, and the Docker image (built nowhere yet). The test audio was synthetic speech.
- Accounts are Apple or email-code sign-ins (see "Accounts and sign-in"). Static keys (`API_KEYS`) still work: no account, so no plan or quota, and 403 on account routes. **Apple identity-token verification is verified only against a locally generated key**, never against Apple's live JWKS or a real token; the Resend mailer is verified only against a fake `fetch`.
- **Apple receipt verification is unverified against a real transaction**; tests inject a fake verifier. Also **Apple server notifications** (`/v1/apple/notifications`) have never received a real one. See "Testing Apple verification" above.
- Rate limits live in Postgres (`rate_events`); check-then-insert is not atomic, so a parallel burst can slightly overshoot.
- No speaker labels, no live transcription, no EU-only provider pinning (OpenRouter cannot pin).
- A crash mid-job requeues it (at the next start of the same `INSTANCE_ID`) only if its audio survives; a crash while writing the outcome fails the job. With a random `INSTANCE_ID` the interrupted job fails as `instance_lost` after 30 minutes instead.
- The Rust client exists (`frontend/src-tauri/src/cloud_client.rs`, tested against a mock of this contract, not against this service). It is not wired into the app: `BACKEND_AVAILABLE` is still false, and nothing yet supplies the service URL or an account token, calls `run_to_completion`, or stores the result.
- One claim loop per process running up to `WORKER_CONCURRENCY` jobs; scale by running more instances, each with its own `INSTANCE_ID` and audio volume (`FOR UPDATE SKIP LOCKED`). Two instances sharing one database is tested; two instances behind one proxy with real separate disks is not.
