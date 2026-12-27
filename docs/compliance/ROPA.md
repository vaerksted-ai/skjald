# Record of processing activities (draft)

Status: **DRAFT, pending legal sign-off.** GDPR art. 30. Controller and processor details are **OPEN** until counsel settles the role question (CLOUD_PRIVACY.md question 1).

**Entity:** Mesh Firm ApS (operator of Skjald Cloud). Registered address, CVR number, contact for data protection, and whether a DPO is required: **OPEN** (a person fills these in).

**Role:** processor for business customers who use Cloud on behalf of their organisation (Team and Enterprise); controller for account, billing and security data. For a consumer on a personal plan: **OPEN**, counsel to decide.

## Activity 1: Cloud transcription and write-up of a meeting

| Field | Entry |
|---|---|
| Purpose | Turn a meeting recording the person chose to process in Cloud into a transcript, speaker labels and a written outcome (summary, decisions, to-dos) |
| Data subjects | The account holder; the other people in the recording (third parties); people named in the transcript |
| Data | Audio; transcript text; outcome text; language; up to 100 saved words (vocabulary); marker times; a speaker cap number (from the chosen count or the calendar invitee count, no names); one voice signature per speaker (numerical embedding). Attendee names are not sent today (PR 404, not merged) |
| Special categories | Not intended. Audio can contain anything said in a meeting. Voice signature: **OPEN**, counsel to say whether it is biometric data (CLOUD_PRIVACY.md question 10) |
| Recipients | Speech-to-text provider; write-up model provider; the host. Today: OpenRouter and the upstream providers it picks. Planned: Azure (speech) and AWS Bedrock (write-up). See `DPA_CHECKLIST.md` |
| Transfers outside the EU/EEA | Today: **possible and unrecorded**, because OpenRouter chooses the upstream provider with no region pin. Planned: none, after the EU routes are live and verified. Mechanism for any remaining transfer (SCCs, DPF): **OPEN** |
| Retention | Audio: deleted when transcription ends (a crash can leave it until the job is deleted or swept). Transcript, outcome, request details, voice signatures: 24 hours (RESULT_TTL_HOURS), then purged by the worker. The app should delete as soon as it has stored them. Provider-side retention: **OPEN** per provider |
| Security measures | TLS in transit (host proxy). Per-install tokens; hashed sessions and codes. Audio on a service volume only during the job. Production refuses to start on the default IP_HASH_SALT (PR 424, merged). The EU routes part of the safety check is PR 416, not merged. Database encryption at rest and backup encryption: **OPEN** |
| Source of data | The person's device uploads it |

## Activity 2: Accounts and sign-in

| Field | Entry |
|---|---|
| Purpose | Identify the account, send one-time codes, verify Sign in with Apple |
| Data subjects | Account holders |
| Data | Email or Apple subject id; app account token; hashed sessions (90 days sliding); hashed one-time codes (10 minutes); Apple refresh token encrypted with AES-256-GCM when the key is set |
| Recipients | Resend (email codes); Apple (identity verification, revocation on deletion) |
| Retention | Until the account is deleted. Deleting the account removes everything, with one exception once the trial is on: a one-way hash of the Apple id and the trial words used are kept in `trial_spent`, so the trial is once per Apple account (OPEN: counsel to confirm this is allowed and how to say it in the privacy policy). The Apple grant is revoked best effort |
| Transfers | Resend and Apple: **OPEN** (region and mechanism) |

## Activity 3: Subscriptions and billing

| Field | Entry |
|---|---|
| Purpose | Know which plan an account has and how many words it may use, including the one-time 3 hour trial for accounts signed in with Apple (off in production while TRIAL_WORDS is 0) |
| Data | Hashed original transaction id, product, tier, period, status; Apple server notifications; Stripe customer and subscription ids for card payments (card billing is off unless STRIPE_BILLING_LIVE is true) |
| Recipients | Apple (App Store); Stripe (card checkout and billing portal) |
| Retention | While the account exists. Accounting retention of invoices under Danish bookkeeping law: **OPEN**, counsel |
| Transfers | Stripe and Apple: **OPEN** |

## Activity 4: Usage ledger

| Field | Entry |
|---|---|
| Purpose | Limits, cost control, invoicing for enterprise pools, abuse prevention |
| Data | Per job: id, account, status, audio seconds, word count, language, model, cost, timestamps. No content |
| Retention | Job row 13 months (LEDGER_RETENTION_MONTHS). Per-job word count kept while the account exists |

## Activity 5: Push notifications

| Field | Entry |
|---|---|
| Purpose | Tell the phone a result is ready |
| Data | iPhone push token. The notification carries no transcript, title or outcome text |
| Recipients | Apple (APNs) |
| Retention | Until account deletion or sign-out of that device; invalid tokens removed on APNs answer |

## Activity 6: Service logs and abuse limits

| Field | Entry |
|---|---|
| Purpose | Operate, debug and protect the service |
| Data | Job id, audio seconds, language, model, cost, error text; client IP stored only as a salted hash for the per-IP install limit |
| Retention | Host journald, 30 days by the documented host setting (MaxRetentionSec=30day). Log shipping to Loki: retention **OPEN**. Backups: **OPEN** |

## Not in scope today

Sync between devices is designed and not built (SYNC_ENABLED=0, routes not mounted). It would be a new activity with its own entry before it ships. The Danish hviske option is dormant (off, nobody allowed, no weights) and is not an activity today.
