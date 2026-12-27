# Skjald Cloud contract v3 (accounts, tiers in words, diarization, push)

Supersedes the account parts of contract-v2.md. The job endpoints (`/v1/jobs`) keep their v1/v2 shape
except where this file says otherwise. This file is the single source of truth for the service, the
Rust core, the iPhone native layer and the UI. If you must change it, edit it in the same change and
say so in your report.

## Accounts and sessions
People sign in; a subscription and a trial belong to the **account**, so they work on every device and
reinstalling does not reset a trial. Anonymous installs (`POST /v1/installs`) are **removed** (the route
may stay behind `ALLOW_ANONYMOUS_INSTALLS=1`, default off, for old tests only).

| | |
|---|---|
| `POST /v1/auth/apple` | `{identityToken, rawNonce, authorizationCode?, platform, appVersion, deviceName?}`. `authorizationCode` is Apple's single-use code from the sheet: when `APPLE_SIGNIN_KEY_P8`/`_KEY_ID`/`APPLE_TEAM_ID` and `TOKEN_ENCRYPTION_KEY` are set the service exchanges it at `appleid.apple.com/auth/token` and stores the refresh token AES-256-GCM encrypted (`accounts.apple_refresh_token_enc`); `DELETE /v1/accounts/me` revokes it first (`/auth/revoke`), best effort, and a failed exchange or revoke never blocks sign-in or deletion. Verifies Apple's identity JWT (JWKS from `https://appleid.apple.com/auth/keys`, `iss=https://appleid.apple.com`, `aud=APPLE_BUNDLE_ID`, `nonce == sha256hex(rawNonce)`, not expired). Upserts the account by Apple `sub`. -> `200 {token, account}` |
| `POST /v1/auth/google` | `{idToken, rawNonce, platform, appVersion, deviceName?}`. `idToken` is the ID token from the app's own Authorization Code + PKCE flow with scope `openid email` (no calendar scope, no offline access). Verifies RS256 against `https://www.googleapis.com/oauth2/v3/certs`, `iss` is `https://accounts.google.com` (or without the scheme), `aud` is one of `GOOGLE_CLIENT_IDS` (the Desktop client and the iOS client are different ids), not expired, and `nonce == rawNonce` (Google echoes the nonce the app sent). Upserts the account by Google `sub`; a **verified** address links to the existing email-code account (the SAME account), an unverified one or one already held by another Google identity gets no email. With `GOOGLE_CLIENT_IDS` unset every token is refused (401). `503` when Google's keys cannot be fetched (retry). -> `200 {token, account}` |
| `POST /v1/auth/email/start` | `{email}`. Always `202` (never says whether the address exists). Sends a 6-digit one-time code (valid 10 minutes, 5 attempts, stored only hashed). Rate limited per address and per IP. |
| `POST /v1/auth/email/verify` | `{email, code, platform, appVersion, deviceName?}` -> `200 {token, account}`, `401` for a wrong or expired code. |
| `POST /v1/auth/dev` | `{email}` -> `{token, account}`, only when `DEV_LOGIN=1` (local testing; refused otherwise with 404). Never enabled in production. |
| `POST /v1/auth/logout` | `204`; revokes this session. |
| `DELETE /v1/accounts/me` | `204`; erases the account, its sessions, devices, push tokens, entitlement bindings, job content and usage ledger. |
| `GET /v1/me` | see below |

`token` is an opaque 32-byte base64url session token, stored only as a SHA-256 hash, valid 90 days, sliding.
`Authorization: Bearer <token>` on everything under `/v1` except `/v1/auth/*` and `/v1/apple/notifications`.
Static `API_KEYS` (beta testers, tooling) still work: no account, no tier, no quota; 403 on account routes.
`account` is `{id, email|null, appAccountToken}`; `appAccountToken` is a UUID the app passes to StoreKit
(`purchase(options: [.appAccountToken(uuid)])`) so Apple's transactions and notifications can be tied to this account.

`GET /v1/me` -> `{account, tier: {id, name, wordsPerPeriod}|null, subscription: {status, expiresAt, willRenew, source: "apple"}|null, usage: {words, limitWords, periodStart, periodEnd}, trial: {wordsLeft}|null}`.
`status` is `active | grace | billing_retry | expired | revoked`.

## Tiers and usage are counted in WORDS
- A tier is `{id, name, wordsPerPeriod, rank}` in a `tiers` table, seeded by migration with **placeholders the
  owner will change** (an `UPDATE` is enough). After migration 206 (`src/migrations/billing.ts`, the source for these numbers): `trial` 10,000 words once per account;
  `entry` (Minimum, 19 kr) 18,000 words per month; `personal` (Standard, 49 kr, formerly Personal Cloud) 70,000; `business` (Business, 119 kr) 170,000;
  `pro` 1,000,000. Enterprise is invoiced outside the app. The tier ids and the table names stay; the commercial names are display names only.
  Product ids map to tiers by env `APPLE_PRODUCT_TIERS` (JSON `{"productId":"personal",...}`).
- A period is the subscription's own billing period (monthly, from `originalPurchaseDate`, as v2 did).
- **Words processed** = the word count of the transcript a job produced (split on whitespace; characters/2 for
  languages written without spaces: zh, ja, th, ko). Counted when a job reaches `done`; a failed or cancelled job
  costs nothing. Outcome writing is included in the price.
- At submit the service reserves an estimate: `audioSeconds / 60 * WORDS_PER_AUDIO_MINUTE` (default 150), with
  `audioSeconds` from the real duration if known, else from `Content-Length` at 32 kbps. Reservations of jobs in
  flight count against what is left. The real count replaces the estimate at `done`; one job may overshoot the limit
  by its own size, the next is refused.
- Errors: `402 {error, code: "no_plan" | "quota_exceeded", tier?, resetsAt?}`; `no_plan` when the trial's words are used up
  and there is no active subscription, `quota_exceeded` when the tier's words for the period are used up.
- A **trial** is one per account. Signing in with Apple (a real Apple ID) is the abuse limit; email accounts are rate limited
  per IP and need a verified code.
- `DAILY_COST_LIMIT_USD`, `MAX_UPLOAD_BYTES`, `MAX_AUDIO_SECONDS`, per-account job rate: as v2.

## Subscriptions are the backend's
- `POST /v1/apple/notifications`: App Store Server Notifications V2. Body `{signedPayload}`; verified against Apple's
  root certificates like transactions; idempotent by `notificationUUID` (table); handles SUBSCRIBED, DID_RENEW, DID_CHANGE_RENEWAL_STATUS,
  DID_FAIL_TO_RENEW (grace / billing_retry), EXPIRED, GRACE_PERIOD_EXPIRED, REFUND, REVOKE, DID_CHANGE_RENEWAL_PREF (tier changes),
  and tells accounts apart by `appAccountToken`, else by `originalTransactionId` already bound. Unknown accounts are stored and
  attached when the app later registers that transaction. Always `200` for a verified payload (Apple retries otherwise).
- `PUT /v1/entitlements/apple` `{signedTransaction}` binds a transaction to the **signed-in account** (restore on another device); `409` if another
  account owns it. A transaction carrying an `appAccountToken` that is not this account's is refused `409`.
- Environment sandbox vs production is read from the transaction, never configured as a single value.
- Refund or revoke ends the plan immediately; expiry ends it at the period end (+ grace if Apple grants one).

## Rights and retention
- Content (transcript, outcome, request vocabulary, audio path) is deleted at `expires_at` (24 h after done). The **row stays as the usage
  ledger**: `id, account_id, status, audio_seconds, words, cost_usd, model, language, created_at, finished_at`. Ledger rows are purged after
  `LEDGER_RETENTION_MONTHS` (13). `DELETE /v1/jobs/{id}` removes content and keeps the ledger row. Account deletion removes everything.

## Runtime
- `WORKER_CONCURRENCY` (default 3) jobs at once per instance. A job is **owned** by the instance that holds its audio (`locked_by`, `heartbeat_at`;
  `LEASE_SECONDS` 60). Startup requeues only this instance's own expired leases. A job whose owner has been silent for `ORPHAN_FAIL_AFTER_MINUTES`
  (30) fails with `instance_lost`. Several instances behind one proxy are safe; an upload is processed by the instance that received it.
- `DELETE /v1/jobs/{id}` on a queued or running job **cancels** it: work stops at the next chunk boundary, audio is deleted, status `cancelled`, no words counted.
  Statuses: `queued | transcribing | writing | done | failed | cancelled`.
- Every request carries `X-Skjald-Client: <platform>/<appVersion>` (`ios/0.4.2`, `macos/0.4.2`). Responses carry `X-Skjald-Api: 3`.
  `MIN_CLIENT_VERSIONS` (JSON `{"ios":"0.4.2","macos":"0.4.2"}`) -> `426 {error, code:"upgrade_required", minVersion, platform}`. A missing header is accepted (old tools) unless `REQUIRE_CLIENT_HEADER=1`.

## Attendee names for the write-up
- The job metadata also accepts `attendees` (array of up to 20 strings, each up to 120 characters, optional): the other attendees of the calendar event the meeting is linked to,
  never the person. The write-up gets them as spelling hints ("Attendees: ...") so names come out as the invite spells them. They are not a list of who spoke, they do not reach
  speech-to-text or diarization, and they are not stored beyond the job request (deleted with the rest of the request at `expires_at`). Absent or empty changes nothing. `POST /v1/outcomes` does not take them yet.

## Diarization (in the service, same models as the app)
- The job metadata gains `diarize` (boolean, default true). It also accepts `speakerCount` (positive integer, optional): how many people
  the person said were in the room. It is a **cap after the cross-window merge, never a target**: past it the least-spoken voices fold into the
  nearest kept one, so a window where only two people spoke still comes back with two. Absent means the service works the number out as before.
  The worker runs sherpa-onnx offline speaker diarization over the whole audio, in parallel with transcription,
  with **the same models the app uses** (pyannote segmentation 3.0 + NeMo `nemo_en_titanet_small` embeddings, see frontend/src-tauri/src/audio/diarization.rs for URLs and thresholds)
  so that embeddings are comparable with the voice prints stored on the device. `DIARIZE_CONCURRENCY` (default 1).
- Result: `transcript[].speaker` is `"S1"`, `"S2"`... (or `null` if diarization failed or was off: the job still succeeds), and
  `speakers: [{id: "S1", seconds, embedding: number[], embeddingModel: "nemo_en_titanet_small"}]` (one averaged embedding per speaker, L2-normalised).
  A speaker with under 1.5 s of speech has `embedding: []` (nothing to match, as in the app). A line gets the speaker with the largest time overlap. The device matches embeddings with its own voice prints and names speakers; **voice prints never leave the device**.

## Which engine transcribed (optional field, additive)
`GET /v1/jobs/{id}/result` may carry `transcription: {engine: "hviske" | "provider" | "mixed", model: string | null}`. It is present only for a
job that went through the Danish engine (hviske on the service's own host, dormant behind `HVISKE_CLOUD_ENABLED`; `cloud/src/hviske.ts`), and absent
for every other job, so an app that does not know the field ignores it and an unchanged service answers exactly as before. `hviske`: every chunk was
transcribed on our host and none was sent to OpenRouter's speech-to-text; `provider`: hviske was tried and every chunk fell back to the general
provider; `mixed`: some of each. The app should say "Danish transcription by hviske on our server" only for `hviske`, and "by a provider" otherwise.
The outcome step is unchanged and always uses the chat model through OpenRouter. The field is stored as `jobs.transcribed_by` (no content; it
survives the 24 h purge like `jobs.model`).

LICENCE: design partners only (CC BY-NC weights cleared by syv.ai for named design partners; not for general subscribers).

## Outcome `sections` (additive, optional)
`outcome.sections` is `[{heading, items: [{t, text}]}]`: the summary as 2-5 topics with short bullets and the moment each was said. Absent when the model did not group.
`outcome.summary` is always present and flat (the bullets' sentences joined), so a client that does not read `sections` is unaffected.

## Outcomes without audio
`POST /v1/outcomes` `{transcript: [{start, speaker, text}], language?, summaryLanguage?}` -> `{outcome}` (same shape as a job's). Needs the same standing as a job (a live plan, or trial words left; otherwise `402` `no_plan` or `quota_exceeded`) and counts its transcript words against that allowance. Limited to
`OUTCOME_REWRITES_PER_DAY` (20) per account and `MAX_OUTCOME_WORDS` (60,000) per call. The transcript text is sent: the privacy copy for Cloud already covers it.

## Push (APNs)
- `PUT /v1/devices/push` `{platform: "ios", token, environment: "development"|"production"}` -> `204`; `DELETE /v1/devices/push` `{token}` -> `204`.
- When a job reaches `done` or `failed` the service sends one APNs notification to the account's iOS devices if configured
  (`APNS_KEY_P8`, `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_TOPIC`=`skjald.vaerksted.ai`, the app's bundle id): `{aps: {alert: {title: "Your meeting is ready"}, "content-available": 1}, jobId}`.
  **No transcript, title or outcome text in a push.** Without the key the sender is a no-op that logs once. Invalid-token responses delete the token.

## App-side seams (Rust and Swift; names are exact)
Tauri commands (camelCase JSON), all in `cloud_account.rs` unless noted:
- `api_cloud_status() -> {signedIn, account: {email}|null, tier: {id, name, wordsPerPeriod}|null, subscription: {status, expiresAt, willRenew}|null, usage: {words, limitWords, periodStart, periodEnd}|null, trialWordsLeft: number|null, appAccountToken: string|null, stale, error, serviceUrl, tokenKind: "session"|"static"|null}`
- Swift `cloudAppleSignIn` resolves `{identityToken, rawNonce, authorizationCode?}` (UTF-8 of `ASAuthorizationAppleIDCredential.authorizationCode`).
- `api_cloud_sign_in_apple() -> status` (iOS: calls the Swift plugin, posts to the service; other platforms: `Err("Sign in with Apple is available on iPhone and iPad.")`)
- `api_cloud_email_start({email}) -> ()`, `api_cloud_email_verify({email, code}) -> status`, `api_cloud_sign_out() -> ()`, `api_cloud_delete_account() -> {serviceDeleted, message}`
- `api_cloud_register_entitlement({signedTransaction}) -> {tier, expiresAt}` (exists; now bound to the account)
- `api_cloud_cancel_job({meetingId}) -> ()` (in `record_flow/cloud_process.rs`)
- `storekit_purchase({id, appAccountToken?})` passes the token to StoreKit.
- Rust seams to iOS Swift: `cloud_apple_ios::sign_in() -> Result<AppleCredential {identity_token, raw_nonce, authorization_code: Option<String>}, String>`; `cloud_push_ios::current_token() -> Option<(String token, String environment)>`;
  `cloud_push_ios::configure_background_poll(base_url, session_token, pending_job_ids)` (Swift keeps them in the Keychain / UserDefaults for the background task).
- New `CloudError` variants: `SignInRequired`, `UpgradeRequired { min_version }`. `NoPlan`/`QuotaExceeded` keep their names; their messages now speak of words.
- Client header on every request: `X-Skjald-Client: ios/<version>` or `macos/<version>`.
