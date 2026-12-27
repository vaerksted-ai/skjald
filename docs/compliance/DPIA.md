# Data protection impact assessment (draft)

Status: **DRAFT, pending legal sign-off.** GDPR art. 35. First pass from the code. Counsel and a person with company authority must complete and sign. Anything not proven by code or a signed document is **OPEN**.

## 1. What is processed and why

A person on a paid plan (or, once the trial is switched on, a one-time 3 hour trial for an account signed in with Apple) chooses Cloud for a meeting. The app uploads the audio. The service re-encodes it, sends chunks of about 5 minutes to a speech-to-text provider, deletes the audio, sends the transcript to a language model to write the outcome, computes one voice signature per speaker, and returns the result. Results are purged after 24 hours. Full flow: `docs/CLOUD_PRIVACY.md` and `ROPA.md`.

Local processing stays the default (ADR-S1). Cloud exists because most phones cannot run the models.

## 2. Why an assessment is needed

Meeting audio is recorded speech of many people, including people who did not choose the product, processed by third-party AI providers at scale. Likely high risk by nature. Counsel to confirm the threshold. Buyers in the public sector will ask for this document.

## 3. Necessity and proportionality

- Purpose limited to producing the transcript and outcome the person asked for.
- Data minimised in the ledger: no content, word counts only.
- Retention short: audio until transcription ends, content 24 hours.
- Alternative exists: local processing, chosen by default. **OPEN:** whether counsel needs the app to show the local alternative at the moment of choosing Cloud.

## 4. Risks and what reduces them

| # | Risk | Today | Reduction | Residual |
|---|---|---|---|---|
| 1 | Audio or transcript reaches a non-EU provider | Possible. OpenRouter picks the upstream provider, no region pin | EU routes: Azure EU speech, Bedrock EU write-up; production refuses to start without them (PR 416) | High until routes are live and verified, **OPEN** |
| 2 | Provider keeps or trains on content | Unknown for speech. Write-up call asks OpenRouter for zero retention (PR 314) | DPA with no training and zero retention per provider; Bedrock retention mode for the chosen model unconfirmed | **OPEN** |
| 3 | Third parties in the recording did not agree | Consent wording in strict-region countries says the recording stays on the machine, which is false for Cloud (CLOUD_PRIVACY.md question 5) | New wording per country, signed off by counsel | High until reworded, **OPEN** |
| 4 | Voice signatures treated as biometric data | Computed on the service, purged at 24 hours, not matched server-side | Counsel decision; possibly explicit consent or removal of the feature in Cloud | **OPEN** |
| 5 | Data left on the host after a crash | Audio can remain until job deletion or sweep | Sweep on startup exists for orphans; verify it covers audio directories, **OPEN** | Low to medium |
| 6 | Unauthorised access to the service or database | Per-install tokens, hashed sessions and codes, database not exposed to the network | Encryption at rest, backup encryption, access log, admin access list: **OPEN** | **OPEN** |
| 7 | Logs hold personal data | Error text and ids; transcript text is not logged by the hviske path; the general path **OPEN** | Verify no content in logs, set log retention | **OPEN** |
| 8 | Erasure cannot reach providers | The service deletes its own copies only | DPAs that require deletion and no retention; wording of what the app may promise | **OPEN** |
| 9 | Scope grows silently (attendee names to the Cloud write-up) | PR 404 not merged. PR 400 (saved words and names to the write-up) is merged but gives them to an on-device model only | Update ROPA and this DPIA before PR 404 ships | Process risk |
| 10 | Subscription or ledger data kept too long | 13 months ledger; word counts for life of the account; a hash of the Apple id and trial words kept after account deletion (`trial_spent`, once the trial is on) | Counsel to approve the periods and the trial hash | **OPEN** |

## 5. Consultation and sign-off

- Data protection officer: required or not, and who: **OPEN**.
- Counsel review: pending. Reviewer, date, outcome: **OPEN**.
- Whether prior consultation with Datatilsynet is needed if residual risk stays high: **OPEN**, counsel.
- Approval to publish any summary on skjald.app: Sebastian.

## 6. Review

Re-run when any of these change: a provider, a region, retention, sync going live, the hviske option being switched on, or the voice-signature feature.
