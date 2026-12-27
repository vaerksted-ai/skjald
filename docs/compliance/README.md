# Skjald Cloud compliance drafts

Status: **DRAFT for counsel. Not legal advice. Not published.** Written 26 Dec 2026, refreshed 27 Dec 2026 against main (commit 11b8018) and `docs/CLOUD_PRIVACY.md`. Every fact that is not in the code or a signed document is marked **OPEN**. Every legal conclusion is **pending legal sign-off**.

Nothing in this folder goes on skjald.app, in the app or in the App Store listing until Sebastian approves it. No EU-only or zero-retention claim may be made anywhere until the EU routes are merged, verified live on the Cloud test host, and counsel signs the wording.

| File | What it is |
|---|---|
| `ROPA.md` | Record of processing activities (GDPR art. 30), processor view for Skjald Cloud |
| `DPIA.md` | Data protection impact assessment, first draft with risks and open decisions |
| `DPA_CHECKLIST.md` | One entry per provider: what we need signed, what we know, what is OPEN |
| `HOSTING_RECORD.md` | Where the service and the database run, and what is still unrecorded |

Out of scope here (owned by other tasks): the public sub-processor list and the customer agreement template (task: Publish sub-processor list and agreement template), the EU routing code (task: Move Cloud processing to EU providers, PR 416 for the fail-closed startup check), the choice of host and speech provider (Magnus, task: Choose Skjald Cloud hosting and speech provider).

## Changes on main since the first draft

Merged, and reflected in these files:

- PR 424: production refuses to start on the default `IP_HASH_SALT`. This is only the salt part of the safety check.
- PR 425: a 3 hour trial for accounts signed in with Apple only, and the Cloud 39 and Cloud 79 tiers. The trial is off in production while `TRIAL_WORDS` is 0 (the compose default), so Cloud is for paid plans until someone switches it on. Deleting an account that used trial words keeps a one-way hash of the Apple id and the trial words used (table `trial_spent`).
- PR 400: saved words and calendar names are given as a spelling hint to an on-device summary model only. Nothing new goes to Cloud or to a remote summary provider. Cloud already sent up to 100 saved words with the audio; that is unchanged.
- PR 402: when a meeting is linked to a calendar event and the speaker count is Auto, the invitee count caps the voices kept, also in the Cloud job request. A number only, no names.
- PR 433: Stripe card checkout shows a withdrawal-right consent and a Terms page draft is in the repo. Card billing is off unless `STRIPE_BILLING_LIVE` is true.
- PR 429: releases build and publish macOS only. No data flow change.

Still open pull requests that change what data goes where. Re-check them before counsel reads the drafts:

- PR 416: production refuses to start with an OpenRouter speech route or without a Bedrock EU model, and the opt-out `ALLOW_NON_EU_PROCESSING`. Not merged (main has only the salt part, PR 424).
- PR 404: attendee names are sent to the Cloud write-up. Adds a data category (names of people). Not merged.

## Human steps these drafts cannot do

1. Open the Azure and AWS accounts for Mesh Firm ApS (a person with company authority).
2. Read and sign each provider DPA (see `DPA_CHECKLIST.md`).
3. Record the hosting region of the service host and the database (see `HOSTING_RECORD.md`).
4. Counsel review and sign-off of this folder, `CLOUD_PRIVACY.md` and the privacy policy.
