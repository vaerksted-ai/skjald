# Data processing agreements: one entry per provider (draft)

Status: **DRAFT, pending legal sign-off.** No agreement below has been read or signed unless it says so. Account owner for every provider is a person at Mesh Firm ApS: **OPEN** until the accounts exist.

For each provider we need: a signed DPA that names us as controller or processor as counsel decides, the sub-processor list of the provider, the region of processing for the exact service we call, retention and training terms for that service, the transfer mechanism for any non-EU hop, and a deletion path.

| Provider | Role in Skjald Cloud | Live today? | What we know | OPEN |
|---|---|---|---|---|
| OpenRouter | Router for speech-to-text and the write-up model | Yes, both steps | Picks the upstream provider; no region field on its transcription request. Write-up call asks for zero retention (PR 314) | Does it offer a DPA that flows down to upstream providers? Can we prove no non-EU hop? Plan is to remove it from production (PR 416, not merged, refuses to start with it for speech) |
| Microsoft Azure (MAI-Transcribe, speech) | Planned EU speech route | No. Code exists behind TRANSCRIBE_ROUTES, no Azure resource | CTO decision 13 Dec: EU region (westeurope, northeurope or swedencentral); Danish supported; no audio storage by default per the Researcher | Microsoft DPA terms for this service not read. Subscription for Mesh Firm ApS not opened (a person). Price after 31 Dec 2026 (limited offer 0.10 USD per hour). Danish quality on our samples |
| Amazon Web Services (Bedrock, Claude) | Planned EU write-up route | No. Code exists, off while OUTCOME_BEDROCK_MODEL_ID is unset | EU inference profile (eu.), never global. Serves from any region the profile lists, so EU only, not Germany only. Model planned: Sonnet 5.5 | AWS DPA and sub-processor list not read. Account not opened (a person). Whether this model allows retention mode none is unconfirmed. Danish sample 5.5 against 4.5 |
| Host of the service and database | Runs API, Postgres, temporary audio | Yes | A Coolify host. Compose caps at 1 vCPU and 4 GB | Provider, region, DPA, backups: see `HOSTING_RECORD.md` |
| Resend | One-time sign-in codes by email | Yes when RESEND_API_KEY is set | Receives address and code | DPA, region |
| Stripe | Card checkout and billing portal | Only when STRIPE_BILLING_LIVE is true (off by default; PR 433) | Customer and subscription data | DPA is standard online terms: read and record; region of processing |
| Apple | Subscriptions, Sign in with Apple, APNs | Yes | Apple terms; service sends APNs a device token and a content-free push. A one-way hash of the Apple id is kept for the once-only trial (not sent to Apple) | Which Apple terms count as the DPA for the revocation and push flows |
| Gladia (fallback speech) | Only if Azure fails | No | France; Danish; online DPA; zero retention needs an Enterprise contract | Not chosen. Do not list as a sub-processor unless used |
| hviske worker (own host) | Danish speech for design partners | No, dormant | Weights CC BY-NC 4.0, cleared by syv.ai for named partners only | Licence question, host. Not a provider; no DPA needed while off |

## Order of work for a person

1. Magnus decides the host and speech provider (his task). The rest follows.
2. Open the accounts for the chosen providers.
3. Read the DPA of each before signing; paste the clause numbers for region, retention, training, sub-processors and deletion into this table.
4. Counsel reviews the set.
5. The public sub-processor list is produced by its own task from this table once the rows are confirmed.
