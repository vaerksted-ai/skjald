# Skjald Cloud: privacy and data flow

Status: draft for a lawyer to review. **Nothing in this file is legal advice, and every legal conclusion
in it is marked "pending legal sign-off"** (the same convention as `frontend/src/lib/consentWording.ts`).
The technical facts are read from `cloud/src`, `cloud/README.md` and `cloud/docs/contract-v2.md` as of
2026-10-01; re-check them against the build you ship.

## What the feature is

Local processing is the default and stays it (ADR-S1). Only a person on the paid cloud plan can choose
**Cloud** for processing (per meeting or in Settings). In that mode the app uploads the meeting's audio to
the Skjald Cloud service (`cloud/`: Hono, Postgres, ffmpeg). The service re-encodes it, sends it in
chunks of about 5 minutes to OpenRouter's speech-to-text, deletes the audio, then sends the transcript to
a chat model through OpenRouter to write the outcome. OpenRouter routes each request to an upstream model
provider of its choosing.

## Data flow

| What | Where | How long | Who processes it | How to delete |
|---|---|---|---|---|
| Audio of a cloud meeting (upload, then a 16 kHz mono MP3 and chunks) | Service disk during the job | Deleted when transcription ends (`worker.ts` removes the job directory); a crash before that leaves it until the job is deleted or swept | Skjald Cloud host; OpenRouter and the upstream provider see each chunk | `DELETE /v1/jobs/{id}`; automatic at the end of transcription |
| Audio chunks in transit to OpenRouter | OpenRouter and the upstream provider | Set by their terms, not by Skjald. Unknown to us | OpenRouter, upstream provider(s) | Cannot be deleted by Skjald. Pending legal sign-off on what to promise |
| Transcript text and outcome (summary, decisions, to-dos) | Postgres `jobs.transcript` / `jobs.outcome` | 24 h (`RESULT_TTL_HOURS`), swept by the worker; the app should delete as soon as it has stored them | Host; the transcript also goes to OpenRouter and an upstream chat model to write the outcome | `DELETE /v1/jobs/{id}`; automatic after 24 h |
| Job request (language, saved words/vocabulary, marker times, source) | Postgres `jobs.request` | Vocabulary and markers are stripped at 24 h with the rest of the content (`retention.ts`); the row stays as the usage ledger (next row). **Decided: content is purged at 24 h, the ledger row is kept** | Host | `DELETE /v1/jobs/{id}` purges content at once; account deletion removes everything |
| Speaker voice signatures (one numerical embedding per speaker, computed in the service from the audio) | Postgres `jobs.speakers`, in memory during the job | 24 h with the transcript, then purged. Returned to the device, which compares them with its own voice prints | Host (the service itself, sherpa-onnx; no third party) | Same as the transcript. **Legal question 10: is this biometric data?** |
| Usage ledger per job: id, account, status, audio seconds, **word count**, language, model, cost, timestamps (no content) | Postgres `jobs` (+ `usage_words`) | `LEDGER_RETENTION_MONTHS` (13) for the job row; the per-job word count in `usage_words` is kept while the account exists | Host | Account deletion (cascades) |
| Account (email or Apple `sub`, app account token), hashed sessions, hashed one-time email codes (10 min) | Postgres `accounts`, `sessions`, `email_codes` | Until the person deletes the account (sessions: 90 days sliding) | Host; **Resend** sends the email codes; **Apple** verifies Sign in with Apple identity tokens | **Delete my cloud account and data** in the app (`DELETE /v1/accounts/me`). Revokes the Sign in with Apple grant first when the service has the means to (Apple refresh token, stored AES-256-GCM encrypted in `accounts.apple_refresh_token_enc`; needs `APPLE_SIGNIN_KEY_P8`, `APPLE_SIGNIN_KEY_ID`, `APPLE_TEAM_ID`, `TOKEN_ENCRYPTION_KEY`); best effort, the deletion proceeds if Apple refuses. Does **not** cancel the Apple subscription. Unverified against real Apple until the owner's device test (DEPLOY.md) |
| Subscription state (hashed original transaction id, product, tier, period, status) and Apple server notifications | Postgres `subscriptions`, `apple_notifications` | While the account exists; unattached subscriptions until attached | Host; Apple's signed data is verified locally against Apple's roots | Account deletion |
| Push token (iPhone) | Postgres `push_tokens` | Until the person deletes the account or signs out of that device | Host; **Apple (APNs)** delivers a content-free notification (no transcript, title or outcome text) | Account deletion; invalid tokens are removed on APNs' answer |
| Service logs (`job_done`, `job_failed`, `route_fallback`: job id, audio seconds, language, model, cost, error text) | Host stdout / log store | Depends on the host's log retention, not set by Skjald | Host | Host-level; pending legal sign-off on retention |
| Session token on the phone (and a beta key, for testers) | App `settings` table, plain SQLite; on iPhone a copy in the Keychain for the background poll | Until the person signs out or deletes the app data | The device | Sign out / Delete everything / reinstall. **Not encrypted by the app** (iOS file protection applies; see `docs/ENCRYPTION.md`) |
| Transcript, outcome and audio after the app has fetched them | On the device, as for any local meeting | Per the person's retention setting | The device | Delete a session, or Delete everything |

Facts that must not be promised: results are **not** region-pinned (OpenRouter cannot pin; processing is
not EU-only), the app does **not** encrypt its own SQLite data, and the Danish model `hviske` (CC BY-NC) is
**not** used in production (`cloud/README.md`: it is for design partners only). See the next section for the
built but dormant option.

## Danish transcription on our own host (built, dormant)

> **LICENCE: design partners only.** hviske's weights are CC BY-NC 4.0. syv.ai cleared them for named design partners; NOT for general
> subscribers. Only allow-listed partner accounts would use it; everyone else keeps the existing speech-to-text path. The code is behind
> `HVISKE_CLOUD_ENABLED=1` (default `0` in `docker-compose.prod.yml`, `.env.example` and every test), an allow list
> (`HVISKE_CLOUD_ALLOWED_ACCOUNTS`, empty means nobody) and a mounted weights folder (`HVISKE_WEIGHTS_DIR`). It is **not deployed**, and
> everything in the rest of this file describes the service with it off.

What changes if it is ever switched on, for a job whose language is Danish and whose account is a design partner on the allow list:

- The audio chunks of that job are transcribed by hviske on **our host** (a child process, `cloud/hviske-worker`) and are **not sent to
  OpenRouter's speech-to-text**. This is a privacy improvement for the speech-to-text step: one recipient fewer for the audio. The chunks
  stay on the service disk only for the job, as today.
- **Language detection still sends a clip.** When the app sends `language: "auto"`, the service detects the language from a 30 s clip on the
  general provider (as it already does when per-language routes exist). That clip is sent to OpenRouter before the service knows the audio is
  Danish. An app that sends `language: "da"` explicitly sends nothing to OpenRouter's speech-to-text.
- **The outcome step is unchanged.** The transcript text still goes through OpenRouter to an upstream chat model to write the summary,
  decisions and to-dos. Danish text therefore still reaches OpenRouter and its providers. Any promise must not say "Danish meetings never
  leave our server".
- If hviske is unavailable or fails on a chunk, that chunk goes to the general provider (OpenRouter) as for every other language, and the job's
  result says so (`transcription.engine`: `hviske`, `provider` or `mixed`; contract-v3.md), so the app can say "Danish transcription by hviske on
  our server" only when it is true.
- The weights are not in the repository or the image; they are mounted by the operator and never downloaded by the service from a public
  address. The transcript text is never written to the log by this code.

Points for counsel (all **pending legal sign-off**):

12. **hviske licence.** Partners are cleared. Is hosting the CC BY-NC 4.0 model for a partner who also pays for a plan still within what syv.ai
    cleared? And if it were ever offered beyond partners: the question to put to syv.ai is in the pull request that added this.
13. **Privacy copy for Danish.** Whether the app and the policy may say that Danish speech-to-text runs on our host and not at OpenRouter,
    given that (a) language detection of an `auto` job sends a clip to OpenRouter, (b) the outcome step still sends the Danish transcript to a
    chat model through OpenRouter, and (c) a failure falls back to OpenRouter's speech-to-text.
14. **The host.** The hviske worker runs on whatever host runs the service; its region and processor terms are the same open questions as the
    service host above (not named here, the owner's call).

## Sub-processors and recipients

| Party | Role | Data | Status |
|---|---|---|---|
| OpenRouter | API router for speech-to-text and the outcome model | Audio chunks, transcript text, the request language | DPA: **open question** |
| Upstream model providers OpenRouter may route to (for example the provider of `openai/whisper-large-v3-turbo` and of the outcome model) | Run the model | Same | Not chosen by Skjald per request; not named by OpenRouter in advance. Provider terms for retention and training: **open question** |
| Microsoft (Azure Speech, MAI-Transcribe) | Speech-to-text, **only when a `TRANSCRIBE_ROUTES` route with `provider: "azure-speech"` is switched on**. Not live today: the code exists, the Azure resource does not. Planned in an EU region (westeurope, northeurope or swedencentral) | Audio chunks, the request language | Microsoft DPA terms for this service: **not read yet, open question**. Do not state EU only processing or zero retention anywhere until a live test on the Cloud test host shows the calls land in the EU and counsel signs the wording |
| Amazon Web Services (Bedrock, Claude Sonnet) | The outcome (write-up) model, **only when `OUTCOME_BEDROCK_MODEL_ID` is set**. Not live today: the code exists, the AWS account does not. Planned through an EU inference profile (`eu.`), never the global one | Transcript text, the request language | AWS DPA and sub-processor list: **not read yet, open question**. Whether the chosen model allows zero retention (retention mode none) is **unconfirmed**. The EU profile may serve a call from any EU region it lists, so this is EU only, not Germany only. Do not state EU only processing or zero retention anywhere until a live test on the Cloud test host shows the call lands in the EU and counsel signs the wording |
| The host that runs the service and Postgres (not chosen or recorded here) | Hosts the API, database and temporary audio | All service data in the table above | Region, DPA, log retention: **open question** |
| Apple | Sells the subscription (StoreKit), provides Sign in with Apple, sends App Store server notifications to the service, and delivers push (APNs) | Identity token and purchase data come **from** Apple; the service sends APNs a device token and a content-free notification | Apple's terms; Sign in with Apple needs the grant revoked on account deletion (built, best effort; the service sends Apple the authorization code and later the refresh token; not yet verified against real Apple) |
| Resend | Sends the one-time sign-in codes by email | The address and the code | DPA and region: **open question** |

## What the app already does

- Local processing is the default; the processing record (`api_get_processing_record`, `processOn`)
  says what actually happens and the privacy sentences follow it (`settings/privacy.ts`, pinned by
  `tests/lib/settingsPrivacy.test.ts`). `processOn` is "cloud" only when a cloud processor really exists.
- Settings > Models already says when the question text goes to a cloud provider; the footer promise is
  shown only when it is true.
- The strict-region persistence hold (`consent.rs`, Germany "everyone must agree") keeps audio in RAM
  until participants agree. This is about local persistence; **it does not by itself cover an upload**.
- Consent records, legal holds, erasure requests, voice-print controls and "Delete everything" exist for
  local data. They do **not** reach data held by OpenRouter or its providers.
- Privacy policy (`PRIVACY_POLICY.md`, `site/privacy.html`) has a Skjald Cloud section. Pending legal
  sign-off.

## Open compliance questions for a lawyer

All answers below are **pending legal sign-off**; none is decided here.

1. **GDPR roles.** The app's marketing says the person is the controller ("You. Skjald processes ... on
   your behalf"). For a business user that may hold; for a consumer, Skjald may be the controller for
   the service. Is Skjald a processor, a controller, or both, per plan (Cloud vs Team)? Pending legal sign-off.
2. **DPA with OpenRouter.** Does OpenRouter offer a DPA, and does it flow down to upstream providers?
   Can zero-data-retention or no-training routing be required per request, and can it be proven?
   Pending legal sign-off.
3. **International transfers.** Region cannot be pinned. Which transfer mechanism (SCCs, DPF) covers
   OpenRouter and each upstream provider, and can the app truthfully say less than "not EU-only"? Pending legal sign-off.
4. **Retention.** Is "audio deleted when transcription ends, results 24 h, metadata kept" acceptable,
   and for how long may usage counters and the install record stay? What of the host's logs and
   backups? Pending legal sign-off.
5. **Consent in strict countries (Germany: everyone must agree).** The announcement wordings say the
   recording "stays on my machine" (DK, DE, FR and the fallback). That sentence is false for a cloud
   meeting. Does uploading change what participants must be told or must agree to (purpose, recipients,
   third-country transfer)? Does the hold-in-RAM gate need to wait for a second, upload-specific
   consent? Wordings in DK/DE/FR must be written and signed off, not machine-translated. Pending legal sign-off.
6. **Special categories and voice.** Audio carries voices of third parties; speaker voice prints stay on
   the device and are not uploaded. Is the audio itself biometric data when uploaded? Pending legal sign-off.
7. **Right to erasure.** The service can delete a job and an install. It cannot delete
   what OpenRouter or a provider holds. What may the app say about that? Pending legal sign-off.
8. **App Store label.** `docs/APP_STORE_PRIVACY.md` says "Label A" with audio on-device only. Cloud mode
   means audio is collected (processed off-device); the label and `PrivacyInfo.xcprivacy` need review
   before cloud is switched on. Pending legal sign-off.
9. **Employer/Team plans.** Is a controller-to-processor agreement needed with Team customers? Pending legal sign-off.
10. **Voice signatures.** The service computes a numerical voice signature (an embedding) per speaker from the uploaded audio to let the device match known voices. It is not stored beyond 24 h and not matched against anything server-side, but does creating it count as processing biometric data for identification (special category)? Is explicit consent needed, and is it covered by the cloud consent? Pending legal sign-off.
11. **Accounts.** Email address or Apple identifier, sessions, subscription link and a word count per account: lawful basis, retention (13 months for the job ledger, account lifetime for the rest), the need for a privacy-relay-email notice, and the Apple rule that Sign in with Apple must be revoked when an account is deleted. Pending legal sign-off.

12. to 14. The dormant Danish-on-our-host option raises three more (the hviske licence, the Danish privacy copy, the host); they are listed under "Danish transcription on our own host" above. Pending legal sign-off.

## Known gaps between the facts and the copy

- Sync between devices is **not built**, and the site no longer claims it. It would store meeting content
  on the server for as long as sync is on, which this document's retention rules (24 h results, audio
  deleted after transcription) do not allow today. It needs its own privacy decisions first (what syncs,
  encryption, retention, conflicts, consent wording, the App Store label) before any code.
- Deleting an account revokes the Sign in with Apple grant only when the four env vars are set and the account signed in with a build that sends the authorization code; otherwise the link stays (the person can remove it in Apple ID settings). Built but unverified against real Apple.
- Account deletion deletes the word count too, with one exception once the 3 hour trial is switched on (`TRIAL_WORDS` empty; it is 0 in production until then): the trial is once per Sign in with Apple account, so deleting an account that used trial words keeps a one-way hash of the Apple id and the trial words used (table `trial_spent`, nothing else). Until the trial is on, re-creating an account gives no free words. The privacy copy needs this line before the trial goes live.
- The Danish site pages (`site/da/`) were not updated with the account text.
- **Sync is designed, not built, and not approved.** The proposed service contract is
  `cloud/docs/contract-v4-sync.md`, the client design is `docs/SYNC_DESIGN.md`, and the questions for counsel
  (consent wording, policy, App Store label, retention, E2EE and data requests, cross-border storage) are in
  `docs/SYNC_LEGAL_BRIEF.md`. Until those are decided, none of the copy in this document describes sync, and the
  "stays on my machine" wording (Q5) and the "no server" label answer (Q8) have not been checked against it.
