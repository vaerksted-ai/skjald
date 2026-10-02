# Skjald Cloud contract v2 (accounts, entitlement, quota)

v1 (`POST/GET/DELETE /v1/jobs...`, see ../README.md) is unchanged except for auth and the new errors below.
This file is the single source of truth for the service, the Rust client and the iOS/web UI.
If you must change it, edit this file in the same change and say so in your report.

## Auth
`Authorization: Bearer <token>` on everything under `/v1` except `POST /v1/installs`.
Two token kinds:
- **install token**: issued by `POST /v1/installs`, stored only as a SHA-256 hash, tied to one install.
- **static key** (`API_KEYS` env, existing): beta testers and tooling. No plan or quota checks unless the env says so.

## Endpoints
| | |
|---|---|
| `POST /v1/installs` (no auth, per-IP rate limited) | body `{platform: "ios"\|"ipados"\|"macos"\|"watchos", appVersion: string}` -> `201 {installId, token}`. The token is returned once. |
| `PUT /v1/entitlements/apple` | body `{signedTransaction: string}`: the StoreKit 2 JWS. Verified server-side against Apple's root certificates (`@apple/app-store-server-library`), product id from env `APPLE_PRODUCT_IDS`, bundle id `skjald.vaerksted.ai` (env `APPLE_BUNDLE_ID`), environment sandbox or production. -> `200 {plan: "cloud"\|"none", expiresAt: string\|null}`. `422` for an invalid or other-app transaction. A transaction already bound to another install is rejected `409` (one subscription, one install; moving is `POST /v1/entitlements/apple/transfer` out of scope). |
| `GET /v1/me` | `{installId, plan, usage: {audioSeconds, limitSeconds, periodStart, periodEnd}, trial: {secondsLeft} \| null}` |
| `POST /v1/jobs` | as v1. New failures: `402 {error, code: "no_plan"\|"quota_exceeded"}`, `413`, `429` with `Retry-After`, `503 {code: "capacity"}` when the daily spend limit is hit. |
| `GET /metrics` | **separate listener**, `127.0.0.1:${METRICS_PORT}` only, Prometheus text format. Never on the public port. |

Multipart rule for `POST /v1/jobs`: the `metadata` JSON field comes first, then `audio`; `Content-Length` is required (the iOS background uploader builds the multipart body as a file).

## Quota and limits (all env, with defaults)
- `TRIAL_SECONDS` (1800): audio seconds an install without a plan may process, once.
- `PLAN_SECONDS_PER_PERIOD` (36000): per entitlement period (monthly, aligned to the subscription's period).
- Usage is counted from `audio_seconds` when a job reaches `done`; a failed job costs nothing. Quota is checked at submit against `audio_seconds` estimated from `Content-Length` (conservative: 32 kbps AAC) and re-checked when the real duration is known (reject at that point with `failed` + `error: "quota_exceeded"`).
- `DAILY_COST_LIMIT_USD` (50): global kill switch, summed from `jobs.cost_usd` for the UTC day.
- `MAX_UPLOAD_BYTES` (500 MB), `MAX_AUDIO_SECONDS` (14400), `INSTALL_JOBS_PER_HOUR` (20), `IP_INSTALLS_PER_DAY` (10).

## Data
Audio is deleted when transcription ends (unchanged). Results expire after `RESULT_TTL_HOURS` (24). Install rows, entitlement bindings (hashed original transaction id), usage counters and job metadata (no transcript text after expiry) are kept; nothing else about the person.

## Implementation notes (as built; these refine the tables above)
- **Install ownership.** An install's jobs have `app_id = "install:<installId>"` and `jobs.install_id`; a static key keeps its configured app id, has no install, and bypasses plan, quota and the per-install rate limit (it still hits `MAX_AUDIO_SECONDS` and the capacity switch). `GET /v1/me`, `PUT /v1/entitlements/apple` and `DELETE /v1/installs/me` answer `403` for a static key.
- **`GET /v1/me` without a plan:** `plan: "none"`, `usage.audioSeconds` = trial seconds used, `usage.limitSeconds` = `TRIAL_SECONDS`, **`periodStart` and `periodEnd` are `null`**, `trial: {secondsLeft}`. With a plan: `trial: null`, period fields are ISO strings (monthly windows counted from the subscription's original purchase date, UTC, day clamped to month length).
- **402 codes.** `no_plan`: no active entitlement and the trial is spent. `quota_exceeded`: the recording does not fit in what is left (trial or plan period). Queued and running jobs' estimates count against what is left, so parallel uploads cannot overshoot. A plan that has expired or was revoked falls back to the trial (which stays spent once used).
- **Extra responses** not in the table: `411` when `Content-Length` is missing, `413` when it exceeds `MAX_UPLOAD_BYTES` (decided from the header, before the body is read), `503` on `PUT /v1/entitlements/apple` when the server has no Apple verifier configured. `429` and capacity `503` carry `Retry-After` (seconds; capacity: until UTC midnight). `POST /v1/installs` 429 is per IP.
- **Estimate.** Submit estimates seconds as `Content-Length * 8 / ESTIMATE_BITRATE_BPS` (default 32000). The worker then re-checks the real duration: over `MAX_AUDIO_SECONDS` fails the job with `error: "audio_too_long"`, over the remaining quota with `error: "quota_exceeded"` (the result route answers `409 {"error":"Failed: quota_exceeded"}`). Neither counts against quota.
- **Usage** is stored in `usage` when a job reaches `done`, so it survives the client deleting the job and the 24 h sweep. Money spent by failed jobs still counts toward `DAILY_COST_LIMIT_USD` (table `daily_cost`, UTC day). Static-key jobs count toward it too.
- **Erasure.** `DELETE /v1/installs/me` -> `204`: deletes the install's jobs (and any audio on disk), usage, entitlement binding and the install; the token stops working at once. The subscription can then be bound to another install. A new install gets a new trial (an install is anonymous; the per-IP limit is the only brake).
- **Rate limiting** is in Postgres (`rate_events`: salted hash of the IP for installs, `jobs:<installId>` for jobs). Not atomic under a parallel burst. Behind a proxy set `TRUST_PROXY=true` and make the proxy overwrite `X-Forwarded-For`, otherwise every client looks like the proxy; set `IP_HASH_SALT`.
- **Logging.** One JSON line per request (`evt:"req"`, `rid`, method, path with ids masked, status, ms), `X-Request-Id` on every response. Tokens, Authorization headers, bodies and Apple payloads are never logged.
- **Migrations.** `schema_migrations(version)`; append-only steps in `src/db.ts` under an advisory lock; step 1 is the old schema, so an existing dev DB upgrades in place.

## Apple configuration
`APPLE_ROOT_CERTS_DIR` (directory of DER `.cer` files: download Apple Root CA G3 and the other roots from https://www.apple.com/certificateauthority/), `APPLE_PRODUCT_IDS` (comma list, must match the product id in the app), `APPLE_BUNDLE_ID`, `APPLE_APP_ID` (numeric App Store id; **required to verify production transactions**, without it only sandbox verifies), `APPLE_ALLOW_SANDBOX` (default true: App Review and TestFlight use sandbox), `APPLE_ONLINE_CHECKS` (OCSP revocation; default false, needs outbound network). Production is tried first, then sandbox.

## Testing Apple verification (NOT yet done: the unit/e2e tests use an injected fake)
1. In App Store Connect create the subscription (product id equal to `APPLE_PRODUCT_IDS` and the app's `SKJALD_CLOUD_PRODUCT_ID`) and a Sandbox Apple Account (Users and Access > Sandbox).
2. Download Apple's root `.cer` files into a directory, set `APPLE_ROOT_CERTS_DIR`, `APPLE_PRODUCT_IDS`, `APPLE_BUNDLE_ID=skjald.vaerksted.ai`, run the service reachable from the phone (HTTPS tunnel is fine).
3. Build the app signed with a paid team, `NEXT_PUBLIC_SKJALD_CLOUD=1`, install on a device signed into the sandbox account (Settings > Developer > Sandbox Apple Account), buy the subscription (sandbox renews every few minutes).
4. The app calls `POST /v1/installs` then `PUT /v1/entitlements/apple` with the transaction JWS. Expect `200 {plan:"cloud", expiresAt}`; `GET /v1/me` shows `plan: "cloud"`. A second install sending the same transaction must get `409`. After the sandbox subscription lapses, `PUT` again returns `plan: "none"`.
5. A failure is `422` (the verifier deliberately logs nothing about why; a wrong root-cert directory, a product id missing from `APPLE_PRODUCT_IDS`, or a production transaction without `APPLE_APP_ID` are the usual causes).
