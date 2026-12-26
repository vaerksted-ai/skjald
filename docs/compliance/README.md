# Skjald Cloud compliance drafts

Status: **DRAFT for counsel. Not legal advice. Not published.** Written 26 Dec 2026 from the code on main (commit c7422bd) and `docs/CLOUD_PRIVACY.md`. Every fact that is not in the code or a signed document is marked **OPEN**. Every legal conclusion is **pending legal sign-off**.

Nothing in this folder goes on skjald.app, in the app or in the App Store listing until Sebastian approves it. No EU-only or zero-retention claim may be made anywhere until the EU routes are merged, verified live on the Cloud test host, and counsel signs the wording.

| File | What it is |
|---|---|
| `ROPA.md` | Record of processing activities (GDPR art. 30), processor view for Skjald Cloud |
| `DPIA.md` | Data protection impact assessment, first draft with risks and open decisions |
| `DPA_CHECKLIST.md` | One entry per provider: what we need signed, what we know, what is OPEN |
| `HOSTING_RECORD.md` | Where the service and the database run, and what is still unrecorded |

Out of scope here (owned by other tasks): the public sub-processor list and the customer agreement template (task: Publish sub-processor list and agreement template), the EU routing code (task: Move Cloud processing to EU providers, PR 416 for the fail-closed startup check), the choice of host and speech provider (Magnus, task: Choose Skjald Cloud hosting and speech provider).

## Changes on main that make these drafts stale

Re-check this list before counsel reads the drafts. Open pull requests that change what data goes where:

- PR 416: production refuses to start with an OpenRouter speech route or without a Bedrock EU model. Not merged.
- PR 404: attendee names are sent to the Cloud write-up. Adds a data category (names of people). Not merged.
- PR 400: saved words and names go to the write-up. Not merged.
- PR 425: a 3 hour Apple-only trial and new tiers. Changes who may use Cloud and what the ledger holds. Not merged.

## Human steps these drafts cannot do

1. Open the Azure and AWS accounts for Mesh Firm ApS (a person with company authority).
2. Read and sign each provider DPA (see `DPA_CHECKLIST.md`).
3. Record the hosting region of the service host and the database (see `HOSTING_RECORD.md`).
4. Counsel review and sign-off of this folder, `CLOUD_PRIVACY.md` and the privacy policy.
