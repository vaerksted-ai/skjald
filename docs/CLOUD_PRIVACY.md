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
| Job request metadata (language, saved words/vocabulary, marker times, source) | Postgres `jobs.request` | Deleted with the job row at 24 h (`sweep` in `worker.ts` deletes the whole row). contract-v2 says job metadata is kept: **the code is stricter than the contract; decide which is intended and make both agree** | Host | `DELETE /v1/jobs/{id}`; all jobs of an install on `DELETE /v1/installs/me` |
| Job metadata: status, audio seconds, language, model, cost, timestamps | Postgres `jobs` | Same row, same 24 h as above | Host | Same |
| Usage counters (audio seconds per period) | Postgres | Kept (needed for quota) | Host | `DELETE /v1/installs/me` (deletes the install, its usage and its entitlement binding, jobs and the install's rate-limit rows) |
| Install record, hashed token, hashed original transaction id (entitlement binding) | Postgres | Kept while the install exists | Host; Apple's JWS is verified locally against Apple's roots, nothing is sent to Apple | `DELETE /v1/installs/me` (implemented in `cloud/src/app.ts`; install tokens only, static keys have no install). Whether the **app** calls it is not wired yet |
| Service logs (`job_done`, `job_failed`, `route_fallback`: job id, audio seconds, language, model, cost, error text) | Host stdout / log store | Depends on the host's log retention, not set by Skjald | Host | Host-level; pending legal sign-off on retention |
| Static API key / install token on the phone | App `settings` table, plain SQLite | Until the person signs out or deletes the app data | The device | Delete everything / reinstall. **Not encrypted by the app** (iOS file protection applies; see `docs/ENCRYPTION.md`) |
| Transcript, outcome and audio after the app has fetched them | On the device, as for any local meeting | Per the person's retention setting | The device | Delete a session, or Delete everything |

Facts that must not be promised: results are **not** region-pinned (OpenRouter cannot pin; processing is
not EU-only), the app does **not** encrypt its own SQLite data, and the Danish model `hviske` (CC BY-NC) is
**not** used (`cloud/README.md`: do not route Danish to it in production without syv.ai's permission).

## Sub-processors and recipients

| Party | Role | Data | Status |
|---|---|---|---|
| OpenRouter | API router for speech-to-text and the outcome model | Audio chunks, transcript text, the request language | DPA: **open question** |
| Upstream model providers OpenRouter may route to (for example the provider of `openai/whisper-large-v3-turbo` and of the outcome model) | Run the model | Same | Not chosen by Skjald per request; not named by OpenRouter in advance. Provider terms for retention and training: **open question** |
| The host that runs the service and Postgres (not chosen or recorded here) | Hosts the API, database and temporary audio | All service data in the table above | Region, DPA, log retention: **open question** |
| Apple | Sells the subscription (StoreKit); the service verifies the JWS locally | Nothing sent from the service to Apple | n/a |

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

## Known gaps between the facts and the copy

- Marketing says Cloud "adds sync between devices and a larger model" (site/index.html, site/da).
  Cloud processing (this document) is what is being built; sync and the larger model are **not built**
  (CLAUDE.md). That copy is not changed here: it is a product decision.
- The metadata-retention mismatch in the table above.
- `DELETE /v1/installs/me` exists in the service; the app does not call it yet (check with the app agent before the policy promises it).
- Usage counters live with the install, so a person who erases the install also resets the free trial's usage: an abuse question, not a privacy one.
