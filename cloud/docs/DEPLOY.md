# Deploying Skjald Cloud

A runbook for putting `cloud/` on a Coolify host, the way Maskin is deployed: a Docker Compose resource,
Postgres beside it, Coolify's Traefik for TLS, Grafana Alloy shipping logs and metrics, Grafana Cloud alert rules.

**Status: nothing here has been deployed.** The image was never built on a Docker daemon (none ran on the
machine this was written on), no host was touched, no secret was set. Read "What I could not verify" at the end
before trusting a step.

## What runs

```
Internet --TLS--> Coolify Traefik --:8787--> skjald-api  (Hono + the worker loop + ffmpeg, user `node`)
                                                |  \--> OpenRouter (and any TRANSCRIBE_ROUTES server)
                                                |  127.0.0.1:9464 on the host: /metrics (Alloy only)
                                                v
                                            skjald-db   (Postgres 16, volume pgdata, no published port)
          volume `audio` -> /data in skjald-api (uploads wait here until transcription ends)
```

One `skjald-api` process serves HTTP and runs the worker. To go faster, run a second instance: jobs are claimed
with `FOR UPDATE SKIP LOCKED`. (A restart requeues every job in `transcribing`, including another instance's;
run one instance until that is changed.)

Files: `cloud/Dockerfile`, `cloud/docker-compose.prod.yml`, `cloud/deploy/` (`.env.prod.example`, `backup-pg.sh`,
`restore-test.sh`, `observability/`), `.github/workflows/cloud-ci.yml` and `cloud-deploy.yml`.

## Speaker diarization (sizing)

The image carries the two diarization models (~46 MB, fetched and sha256-verified at build). Each diarization runs in a
child process, one at a time per instance by default (`DIARIZE_CONCURRENCY=1`), one ONNX thread. See the measured
real-time factor and memory in the README's diarization section before choosing `DIARIZE_CONCURRENCY` and how many
instances to run: diarization is CPU-bound and runs in parallel with transcription (which waits on OpenRouter).
`/ready` reports `diarization.available`; false means the models are missing (rebuild the image), and jobs then finish
without speakers. Set `DIARIZE_ENABLED=0` to turn it off.

## Resource budget

Skjald Cloud shares a Coolify host (2 vCPU, 8 GB RAM) with Maskin v2, which normally uses about 0.5 vCPU and peaks near
1 vCPU. So the whole stack is capped at **1 vCPU and 4 GB RAM**, in `docker-compose.prod.yml`, so that a bad diarization
job cannot starve Maskin. Coolify's own limit fields do not apply to Docker Compose apps, which is why the cap lives in
the file (Compose v2 honours `deploy.resources.limits` outside Swarm).

| Service | CPU | Memory | Override in Coolify's Environment tab |
|---|---|---|---|
| `skjald-api` | 0.75 | 3584 MB | `API_CPUS`, `API_MEMORY` |
| `skjald-db` | 0.25 | 512 MB | `DB_CPUS`, `DB_MEMORY` |
| Total | 1.0 | 4096 MB | |

An override needs a redeploy, and the numbers across both services should still add up to the budget you agreed for the
host. The swap limit follows the memory limit (`memswap_limit` uses the same variable), so there is no swap: a runaway
is killed instead of thrashing the shared host.

**Diarization sets the memory and CPU use.** The audio is diarized in 20 minute windows (`DIARIZE_WINDOW_SECONDS`, 1200), so
memory follows the window and not the length of the recording. Measured on linux with one thread (a 4 speaker file repeated):
36 minutes peaked at 1.1 GB, 2 hours at 1.2 GB, and before windows a 36 minute file at 1.3 GB and still growing with length.
A real meeting with many short turns will need more per window than that repeated file (not measured), so check the container memory
on the first long real job and keep the rest of the 3.5 GB for Node, ffmpeg and up to `WORKER_CONCURRENCY` jobs.
CPU is the other cost: about 0.12 CPU-seconds per audio second (measured: 2 hours took 14.5 minutes on one core), so under the
0.75 CPU cap a 2 hour recording needs about 20 minutes of wall clock and a 4 hour one about 40 (not measured). The older figure of
0.5 came from a 2018 Mac. `DIARIZE_MAX_SECONDS=7200` (the compose default, 2 hours) is the longest measured. A recording longer
than that is not diarized (`diarize_skipped`, `reason: too_long`): the job finishes with a transcript and no speaker labels, and the
Mac finds the speakers itself. To go to 4 hours (`MAX_AUDIO_SECONDS`), set it to 14400 and watch the first long job's
`diarize_done` seconds and the container memory. If the host shows OOM kills, lower `DIARIZE_WINDOW_SECONDS`,
`DIARIZE_MAX_SECONDS` or `WORKER_CONCURRENCY` before raising `API_MEMORY`.

**When the memory limit is hit.** The kernel kills one process in the container. The diarization child is normally the
largest, and its death is a clean failure of that one job: `diarize_failed` in the log, and the job finishes without
speakers. If the kernel picks the API process instead, the container restarts (`restart: unless-stopped`) and the jobs it
owned go back in the queue under the same `INSTANCE_ID`. Which one it picks was not tested (see "What I could not verify").
Check with `docker inspect <skjald-api container> --format '{{.State.OOMKilled}}'` and `docker stats`.

Check the limits are in effect: `docker compose -f docker-compose.prod.yml config` shows `cpus` and `memory` under both
services, and `docker stats --no-stream` on the host shows the limit in its MEM USAGE / LIMIT column.

## Host prerequisites

- A Coolify v4 host (the same kind as Maskin's; it can be the same server) with Docker, 2 vCPU, 2 GB RAM and 20 GB free
  disk as a starting point (not measured: uploads are up to 500 MB each, so size `/data` for your peak concurrency).
- Outbound HTTPS to `openrouter.ai` (and to any `TRANSCRIBE_ROUTES` host, for example `<resource>.cognitiveservices.azure.com`, and to `bedrock-runtime.<BEDROCK_REGION>.amazonaws.com` when `OUTCOME_BEDROCK_MODEL_ID` is set). Apple OCSP only if `APPLE_ONLINE_CHECKS=true`.
- An OpenRouter account with credit and a **monthly spend limit** on the key (belt and braces next to `DAILY_COST_LIMIT_USD`).
- Apple's root certificates on the host, for StoreKit verification:
  `sudo mkdir -p /opt/skjald/apple-roots` and put the DER `.cer` files from https://www.apple.com/certificateauthority/
  there (Apple Root CA - G3 at least; the library also wants the others it lists), `sudo chmod -R a+rX /opt/skjald`.
  Without them everything works except `PUT /v1/entitlements/apple`, which answers 503.
- Grafana Cloud (the Maskin stack works: use a separate folder `Skjald`), and Alloy on the host
  (see "Observability").

## Domain and TLS

1. Pick a name, e.g. `cloud.skjald.app`. Create an `A` record to the Coolify host (DNS is yours to do).
2. In Coolify: **New resource -> Public/Private repository -> vaerksted-ai/skjald**, build pack **Docker Compose**,
   **base directory** `/cloud`, **compose file** `/docker-compose.prod.yml`.
3. On the `skjald-api` service set the domain to `https://cloud.skjald.app:8787`. The `:8787` is the container
   port (as with Maskin's `app`); Coolify's Traefik requests a Let's Encrypt certificate on its own.
4. Do not give `skjald-db` a domain. Leave "Auto deploy" **off**: `cloud-deploy.yml` (or the Deploy button) is the
   only trigger, so a merge cannot ship without the readiness check.
5. If you run behind Cloudflare, use DNS-only (grey cloud) first: its default upload and timeout limits (100 MB on free plans)
   break large recordings.

## First test with named testers (staging)

Use this before launch: a real host and the real iPhone app, but only people you name can sign in, and spend is capped.
Do the rest of this runbook (host, domain/TLS, secrets, first deploy) as written; set these values in Coolify's environment for the service:

| Variable | Value for the test | Why |
|---|---|---|
| `NODE_ENV` | `staging` | Anything but `production` turns on developer sign-in; production never allows it |
| `DEV_LOGIN` | `1` | Lets the service print a tester's sign-in code in its log (no mail provider needed) |
| `DEV_LOGIN_EMAILS` | the testers' emails, comma-separated, e.g. `you@example.com,magnus@example.com` | **Required on a host that is not a laptop.** Only these addresses can sign in or get a printed code; everyone else gets nothing. Without it the service logs `dev_login_needs_allowlist` and signs nobody in |
| `TRIAL_WORDS` | `0` | Free words per account, once. **0 in production until the new ladder goes live: Skjald Cloud is for paid plans only.** To switch the trial on, set it to empty: the `trial` tier applies (27,000 words, 3 hours), once per Sign in with Apple account, and email-code and Google accounts get none. Any number set here is an override for every account. Set it high (for example `100000`) only on a test server, to try several meetings without a subscription |
| `CORS_ALLOWED_ORIGINS` | no | no | empty | Browser origins that may call the API, comma separated, exact `scheme://host[:port]`, no `*`. Empty: no CORS headers, the service answers as before. Set it to the web app's address. |
| `DAILY_COST_LIMIT_USD` | `3` | Hard stop on the day's OpenRouter spend; set a monthly cap on the key itself too |
| `WORKER_CONCURRENCY` | `2` | Gentle on a small host |
| `DIARIZE_ENABLED` | `1` | See "Speaker diarization" above. The image has never been built or run on Linux: if the log shows `diarize_failed`, set `0`; jobs still succeed without speakers |
| `INSTANCE_ID` | `skjald-1` (keep it) | Owns the audio on the `/data` volume across deploys |
| `OPENROUTER_API_KEY`, `POSTGRES_PASSWORD`, `IP_HASH_SALT` | new random values (`openssl rand -hex 24`) | A fresh OpenRouter key made for this service, with a monthly credit cap |

**How a tester signs in.** In the app: Settings > Skjald Cloud > "Email me a code", their address. The code is not emailed: open the service's logs in Coolify and search for `dev_login_code`. The line has `to` and `code`; the code is valid 10 minutes. (With a Resend key and a verified domain set instead of `DEV_LOGIN`, real emails are sent and none of this is needed.) The beta key path (`API_KEYS`, "Beta key" in the developer panel) also works and needs no sign-in.

**What to look at first.**
1. `curl https://<your host>/health` and `/ready` (200; `ready` shows diarization available or not).
2. Sign in from the app, choose Cloud under Settings > Process on, import a short audio file: the logs show `job_done` with words, language and cost, and the meeting appears with a transcript, speakers (if diarization works) and an outcome.
3. Record 2 minutes on the phone, lock the phone during the upload (`docs/DEVICE_TESTING.md`).
4. The usage: Settings > Skjald Cloud shows words used of the trial.

**Turning it off.** Remove `DEV_LOGIN` (or set `NODE_ENV=production`): the printed codes and developer sign-in stop at once, and existing sessions keep working until they expire (90 days) unless you delete the accounts. Nothing else changes.

## Environment and secrets

Enter these in Coolify's Environment tab. `deploy/.env.prod.example` has the same list to paste from. Anything
marked **secret** must be set as a secret there and never appears in the compose file (it only has `${NAME}` references).
A missing required one fails the deploy with a message naming it.

| Variable | Secret | Required | Default | What it is |
|---|---|---|---|---|
| `POSTGRES_PASSWORD` | **yes** | yes | | Database password. Use `openssl rand -hex 24`; it is inside `DATABASE_URL`, so no `@ : / #`. |
| `OPENROUTER_API_KEY` | **yes** | yes | | Create a key just for this service. |
| `API_KEYS` | **yes** | yes | | `skjald:<hex>[,other:<hex>]`. Static keys for testers and tooling; they bypass plan and quota. |
| `IP_HASH_SALT` | **yes** | yes | | Salt of the stored client-IP hash and key of the stored sign-in code hashes. Production refuses to start when it is empty, shorter than 16 characters or the public default `skjald-cloud`. Changing it resets per-IP install counters and invalidates codes in flight, nothing else. |
| `POSTGRES_USER`, `POSTGRES_DB` | no | no | `skjald` | |
| `TRUST_PROXY` | no | no | `true` | Take the client IP from `X-Forwarded-For`. Correct behind Traefik, wrong when exposed directly. |
| `DAILY_COST_LIMIT_USD` | no | no | `50` | Global kill switch per UTC day. Set it to what you can afford to lose in a day. |
| `RESULT_TTL_HOURS` | no | no | `24` | How long a result waits for pickup. |
| `TRANSCRIBE_MODEL`, `OUTCOME_MODEL` | no | no | see `.env.prod.example` | OpenRouter model ids. |
| `TRANSCRIBE_ROUTES` | **yes in production** (startup refuses without an EU route) | no | empty | Per-language routes (JSON). A route's `apiKeyEnv` names another env var, which is then a secret too, and **it must be listed under `environment:` in `docker-compose.prod.yml`** (compose forwards only the variables it lists; `AZURE_SPEECH_KEY` and `DA_ASR_KEY` are there, add a line for any other name). `provider: "azure-speech"` sends speech to Azure Speech (MAI-Transcribe) on the resource named by `baseUrl`; create that resource in `westeurope`, `northeurope` or `swedencentral` for EU only processing (see cloud/README.md). |
| `SHUTDOWN_GRACE_SECONDS` | no | no | `100` | How long a stop waits for the jobs in flight; the ones still running then go back in the queue. Keep below the compose `stop_grace_period` (130 s). |
| `INSTANCE_ID` | no | no | `skjald-1` (compose) | Names this replica in `jobs.locked_by`. **Keep it stable across restarts**: on start a replica requeues only the jobs carrying its own id, so a random id after each deploy would leave the interrupted jobs to fail as `instance_lost` after `ORPHAN_FAIL_AFTER_MINUTES`. One id per replica, each with its own `/data` volume. |
| `WORKER_CONCURRENCY` | no | no | `3` | Jobs transcribed at once per instance. |
| `OPENROUTER_CONCURRENCY` | no | no | `6` | Provider calls in flight across all jobs of an instance (`WORKER_CONCURRENCY` x `TRANSCRIBE_CONCURRENCY` chunks must not stampede the gateway). |
| `OPENROUTER_CHAT_PROVIDERS` | no | no | `anthropic,google-vertex,amazon-bedrock` | OpenRouter provider slugs the write-up (chat) call may use. Every chat call also asks for zero data retention, no data collection and no fallback providers; a model with no such endpoint at these providers fails the call. Speech to text is not covered (OpenRouter transcription is not pinned: see "EU only startup check"). |
| `OUTCOME_BEDROCK_MODEL_ID` | **yes in production** (startup refuses without it) | no | empty | Sends the write-up (chat) call to AWS Bedrock instead of OpenRouter, with no fallback back to OpenRouter. Must be an EU inference profile id starting with `eu.` (for example `eu.anthropic.claude-sonnet-5-5`); the `global.` profile routes worldwide and is refused at startup. A route's `outcomeModel` is an OpenRouter name and is ignored while this is set. |
| `ALLOW_NON_EU_PROCESSING` | no | no | `0` | `1` lets a production start without the EU pinning the startup check requires (OpenRouter speech route, no Bedrock): the problems are logged as `non_eu_processing` warnings. The salt check never relaxes. Leave unset; do not call the service EU only while it is set. See "EU only startup check". |
| `BEDROCK_API_KEY` | yes when the model id is set | **yes** | empty | Bedrock API key (bearer token). Give it an IAM policy that can only invoke the one profile. |
| `BEDROCK_REGION` | no | no | `eu-central-1` | Region of the Bedrock endpoint; must start with `eu-`. The EU profile may serve the call from any EU region it lists (Frankfurt, Stockholm, Milan, Spain, Ireland, Paris): EU only, not Germany only. |
| `BEDROCK_PRICE_IN_PER_MTOK_USD`, `BEDROCK_PRICE_OUT_PER_MTOK_USD` | no | no | `0` | USD per million input and output tokens. Bedrock reports no cost, so with 0 the ledger records 0 for the write-up. |
| `LEASE_SECONDS` | no | no | `60` | The worker heartbeats its jobs every `LEASE_SECONDS`/3. |
| `ORPHAN_FAIL_AFTER_MINUTES` | no | no | `30` | A running job whose owner has been silent this long fails with `instance_lost` and its words are un-reserved. |
| `LEDGER_RETENTION_MONTHS` | no | no | `13` | Finished job rows (the usage ledger: no transcript, outcome or audio) are deleted after this. Content itself goes at `RESULT_TTL_HOURS`. |
| `MIN_CLIENT_VERSIONS` | no | no | `{}` | JSON `{"ios":"0.4.2","macos":"0.4.2"}`. A client (header `X-Skjald-Client: ios/0.4.1`) below its platform's minimum gets `426 upgrade_required`. Raise it to retire a release. |
| `REQUIRE_CLIENT_HEADER` | no | no | `0` | `1`: a request without `X-Skjald-Client` also gets 426. Leave at 0 while old tools exist. `/health`, `/ready`, `/v1/apple/notifications` are always exempt. |
| `METRICS_HOST_PORT` | no | no | `9464` | Host loopback port for `/metrics`. |
| `API_CPUS`, `API_MEMORY` | no | no | `0.75`, `3584M` | CPU and memory limit of `skjald-api` (see "Resource budget"). The swap limit follows `API_MEMORY`. |
| `DB_CPUS`, `DB_MEMORY` | no | no | `0.25`, `512M` | CPU and memory limit of `skjald-db`. The swap limit follows `DB_MEMORY`. |
| `DIARIZE_MAX_SECONDS` | no | no | `7200` | Longest recording that is speaker-separated; a longer one is transcribed without speaker labels (the Mac then finds them). The diarizer works in `DIARIZE_WINDOW_SECONDS` (1200) windows, so memory does not grow with this; time does (see "Resource budget"). The code's own default, used outside this compose file, is 14400. |
| `HVISKE_ALLOWED_EMAILS` | no | for the Danish model | empty | Comma-separated emails that may download the Danish model (case does not matter). Empty: nobody can. There is no wildcard: only named design partners, and opening it wider is a reviewed code change, not an env edit. |
| `HVISKE_MODEL_HOST_DIR` | no | no | `/opt/skjald/hviske` | Host folder with the model's files and `manifest.json`, mounted read-only at `/models/hviske`. |
| `APPLE_PRODUCT_TIERS` | no | for paid plans | `{}` | JSON `{"<product id>":"<tier id>"}`. The keys must equal the product ids in App Store Connect (and `SkjaldTier.productID` in the app); the value is a tier id from the `tiers` table (`entry`, `personal`, `business`, `cloud29`, `cloud39`, `cloud59`, `cloud79`, `cloudunlimited`; `pro` and `enterprise` exist but are not sold through the App Store). Set it to `{"3002":"personal","3003":"business","3004":"entry","3005":"cloud39","3006":"cloud79","3007":"cloudunlimited"}`: 3002 is Personal Cloud (49 kr), 3003 is Business (119 kr), 3004 is Skjald Entry (19 kr; **3004 is an assumed id** until App Store Connect confirms it), 3005 is Cloud 39 (6 hours), 3006 is Cloud 79 (14 hours) and 3007 is Cloud Unlimited (149 kr). The older Personal Cloud, Business and Skjald Entry products stay mapped so existing subscriptions still resolve. A product not listed is refused. |
| `STRIPE_SECRET_KEY` | no | for card payments | unset | Stripe key (restricted: Customers write, Checkout Sessions write, Billing Portal write, Prices read). Unset: `POST /v1/billing/checkout` and `/portal` answer 503. Removing a customer on account deletion needs Customers write. |
| `STRIPE_WEBHOOK_SECRET` | no | for card payments | unset | `whsec_...` of the Stripe webhook endpoint `https://<service>/v1/webhooks/stripe`, subscribed to `customer.subscription.created`, `.updated` and `.deleted`. Unset: the webhook answers 503. |
| `STRIPE_PRICE_TIERS` | no | no | personal, business, Cloud 29, Cloud 39, Cloud 59, Cloud 79 and Cloud Unlimited | JSON `{"<price lookup key>":"<tier id>"}`. The card plans on sale are `skjald_cloud_29_monthly` (29 kr, 36,000 words a month), `skjald_cloud_39_monthly` (39 kr, 54,000 words: 6 hours), `skjald_cloud_59_monthly` (59 kr, 81,000 words), `skjald_cloud_79_monthly` (79 kr, 126,000 words: 14 hours) and `skjald_cloud_149_monthly` (Cloud Unlimited, 149 kr, 540,000 words: the 60 hour fair-use line, enforced like any allowance), VAT included, read from Stripe by lookup key. `skjald_cloud_personal_monthly` and `skjald_cloud_business_monthly` stay in the map so an old subscription still resolves; a key with no active price is left out of `/v1/billing/prices`. A price not listed is ignored, because the Stripe account also sells Maskin. The sign-in and buy page on skjald.app calls the service from the browser, so `CORS_ALLOWED_ORIGINS` must include `https://skjald.app`. |
| `STRIPE_TOPUP_LOOKUP_KEY` | no | no | `skjald_cloud_topup_hour` | The lookup key of a one-time Stripe price for one extra Cloud hour (6 kr). The buy page sells it in packs of 10 hours (60 kr): `/v1/billing/topup` takes `hours` of 10, 20, 30 or 40. Create it in Stripe (DKK, one time, tax behaviour set there) before top-ups can be sold; with no active price `/v1/billing/topup` answers 502 and `/v1/billing/prices` leaves the `topup` row out. The Stripe webhook endpoint must also send `checkout.session.completed`, `checkout.session.async_payment_succeeded` and `charge.refunded` (a full refund takes the top-up hours off the balance; a partial refund is only logged). |
| `STRIPE_BILLING_LIVE` | no | for card payments | off (empty) | The switch for card billing. Unset, empty or `false`: `/v1/billing/checkout` and `/v1/billing/topup` answer 503, and the webhook checks the signature, logs and answers 200 without writing anything (no subscription, top-up, refund or dispute, and no `stripe_events` row, so events can be replayed once it is on). Only a person sets `true`, after the terms URL below is set in the Stripe Dashboard and the card test purchase has passed. |
| `STRIPE_TERMS_URL` | no | no | `https://skjald.app/terms` | The page the required consent box at checkout links to (the buyer asks us to start now and accepts losing the right of withdrawal). Stripe refuses a Checkout that asks for the box until the same URL is saved in the Dashboard under Settings > Public details > Terms of service. |
| `STRIPE_SUCCESS_URL`, `STRIPE_CANCEL_URL` | no | no | `https://skjald.app/thanks.html` | Where Checkout and the billing portal send the person back. |
| `APPLE_TOPUP_PRODUCT_ID` | no | no | `3008` | the App Store consumable that sells one pack of 10 extra hours (60 kr). `PUT /v1/topups/apple` credits it once per purchase. `3008` is an assumed id until the consumable is created in App Store Connect; the app's `PlanConfig.topupProductID` must match. |
| `APPLE_BUNDLE_ID` | no | no | `skjald.vaerksted.ai` | the app's bundle id: the `aud` of its Apple identity token |
| `APPLE_APP_ID` | no | for production receipts | empty | Numeric App Store id. Empty is treated as unset. |
| `APPLE_ALLOW_SANDBOX` | no | no | `true` | Set `false` once real subscriptions are live. |
| `APPLE_ROOT_CERTS_HOST_DIR` | no | no | `/opt/skjald/apple-roots` | Host directory bind-mounted read-only at `/certs/apple`. |
| `TRIAL_WORDS`, `WORDS_PER_AUDIO_MINUTE`, `MAX_AUDIO_SECONDS`, `INSTALL_JOBS_PER_HOUR`, `IP_INSTALLS_PER_DAY`, ... | no | no | see `contract-v2.md` | Not in the compose file: add a line there to expose one. |

Set by the compose file, not by you: `DATABASE_URL`, `DATA_DIR=/data`, `PORT=8787`, `METRICS_PORT=9464`,
`METRICS_HOST=0.0.0.0` (inside the container; the host side is bound to loopback), `APPLE_ROOT_CERTS_DIR=/certs/apple`,
`SOURCE_COMMIT` (Coolify fills it; it labels `skjald_build_info`).

## First deploy

1. Create the resource and the variables above. Deploy. The first build takes a few minutes (ffmpeg layer, pnpm).
2. Watch for `skjald-db` healthy, then `skjald-api` healthy. The api migrates the schema on start.
3. On the host, install Alloy and the alerts (next section), and the backup cron (below).
4. Run the checklist and the smoke tests.

### First-deploy checklist

- [ ] `curl -fsS https://<domain>/health` is `{"ok":true}` and `/ready` is 200 with all four checks true.
- [ ] `curl -s -o /dev/null -w '%{http_code}' https://<domain>/metrics` is **404** (the public port never serves it).
- [ ] On the host: `curl -s 127.0.0.1:9464/metrics | head` shows `skjald_*` series.
- [ ] `docker ps` on the host shows only `127.0.0.1:9464->9464` as a published port of this stack: nothing on 5432 or 8787, and nothing bound to `0.0.0.0`.
- [ ] `docker exec <skjald-api container> id` says `node`, and `docker exec <id> sh -c 'touch /data/x && rm /data/x'` works.
- [ ] The smoke test below passes end to end.
- [ ] Grafana: `up{job="skjald-cloud"}` is 1, `skjald_build_info` has the commit, the LogQL query
  `{service_name="skjald-api"} | json | evt="listening"` returns a row. (Status pages lie: a collector that validates
  and reports healthy can still ship nothing. Run the queries.)
- [ ] The alert rules are imported and **one fires on purpose** (see "Alerts and what to do"), reaching the contact point.
- [ ] A backup ran and a restore into a scratch database worked.
- [ ] `DAILY_COST_LIMIT_USD` is set deliberately, and the OpenRouter key has its own monthly limit.
- [ ] Host journald keeps up to 30 days (the privacy policy's log retention line depends on it): the drop-in under "Host log retention" below is in place, `systemd-analyze cat-config systemd/journald.conf` shows it, and `journalctl CONTAINER_NAME=<skjald-api container> --since "30 days ago" | head` returns lines.

### Host log retention

The compose file sends the `skjald-api` and `skjald-db` logs to the host's journald, not to Docker's json-file, because json-file can only be capped by size and cannot promise "up to 30 days". The time limit is set on the host, once, before the first deploy:

```ini
# /etc/systemd/journald.conf.d/30-retention.conf
[Journal]
Storage=persistent
MaxRetentionSec=29day
MaxFileSec=1day
```

Then `sudo systemctl restart systemd-journald`. Why 29 days and 1-day files: journald deletes a whole file only once its newest line is older than `MaxRetentionSec`, so a line can live up to one file (`MaxFileSec`) longer than that. With 1-day files, 29 days keeps every line for at most about 30. The default of one file a month would keep lines for up to about two months.

Checks, in this order:

1. `systemd-analyze cat-config systemd/journald.conf` shows the drop-in is picked up.
2. `journalctl CONTAINER_NAME=<skjald-api container> --since "30 days ago" | head` shows the Docker journald driver is writing.
3. `docker logs <skjald-api container>` still returns lines. That is the path Coolify's log view and Alloy use.

This limit is **host-wide**. If the host is shared with the Maskin stacks, read the current `/etc/systemd/journald.conf` and its drop-ins first, so 30 days does not cut another stack's history. Alloy reads the containers through the Docker socket (`loki.source.docker`), so switching the driver does not stop shipping to Loki; the Grafana Cloud Loki retention is a separate setting on the stack and is checked separately.

## Smoke tests

Replace `BASE`. These were run against a local build of the production image's file layout with the real OpenRouter
key (a 20 s tone, cost about $0.00007); the transcript is empty because it is a tone, which is the point of a cheap check.

```bash
BASE=https://cloud.skjald.app
curl -fsS $BASE/health; echo
curl -fsS $BASE/ready; echo                       # {"ready":true,"checks":{"database":true,"ffmpeg":true,"dataDir":true,"accepting":true}}
curl -s -o /dev/null -w 'metrics on public port: %{http_code}\n' $BASE/metrics   # 404
curl -fsS $BASE/openapi.json | head -c 120; echo

# An anonymous install, as the app does it. The token is shown once.
TOKEN=$(curl -fsS -X POST $BASE/v1/installs -H 'content-type: application/json' \
  -d '{"platform":"macos","appVersion":"smoke"}' | python3 -c 'import sys,json;print(json.load(sys.stdin)["token"])')
curl -fsS $BASE/v1/me -H "authorization: Bearer $TOKEN"; echo    # plan none, trial.secondsLeft 1800

# A 20 s file (any m4a/mp3/wav works; `metadata` must come before `audio`).
ffmpeg -y -v error -f lavfi -i sine=frequency=440:duration=20 -c:a aac -b:a 32k /tmp/tone.m4a
ID=$(curl -fsS -X POST $BASE/v1/jobs -H "authorization: Bearer $TOKEN" \
  -F 'metadata={"language":"en","vocabulary":[],"markersMs":[],"source":"mac"}' -F audio=@/tmp/tone.m4a \
  | python3 -c 'import sys,json;print(json.load(sys.stdin)["jobId"])')
until curl -fsS $BASE/v1/jobs/$ID -H "authorization: Bearer $TOKEN" | tee /dev/stderr | grep -qE '"(done|failed)"'; do sleep 2; done
curl -fsS $BASE/v1/jobs/$ID/result -H "authorization: Bearer $TOKEN"; echo
curl -s -o /dev/null -w 'delete job: %{http_code}\n' -X DELETE $BASE/v1/jobs/$ID -H "authorization: Bearer $TOKEN"
curl -s -o /dev/null -w 'erase install: %{http_code}\n' -X DELETE $BASE/v1/installs/me -H "authorization: Bearer $TOKEN"
```

Also upload one file larger than 100 MB **through the real domain** (a long m4a, not a tone) to find out whether the
proxy path accepts it; the local run never went through Traefik.

### Sandbox StoreKit test

Not run yet. The steps are in `cloud/README.md` ("Testing Apple verification"). In short: the product exists in
App Store Connect and its id is in `APPLE_PRODUCT_TIERS`; Apple's roots are in `/opt/skjald/apple-roots` (the checklist's
`/ready` does not check them: `PUT /v1/entitlements/apple` answering **503** means the verifier did not load, see
the `apple_verifier_unavailable` log line); a paid-team build with `NEXT_PUBLIC_SKJALD_CLOUD=1` on a device signed
into a Sandbox Apple Account buys the subscription; then `GET /v1/me` shows `plan: "cloud"`, a second install sending
the same transaction gets 409, and **a 422 is almost always** the wrong root directory, a product id missing from
`APPLE_PRODUCT_TIERS`, or (production) no `APPLE_APP_ID`. Leave `APPLE_ALLOW_SANDBOX=true` for this and for App Review.

## Observability

Everything is adapted from Maskin's `observability/coolify-host/` in `cloud/deploy/observability/`; nothing there edits Maskin.

- **Logs.** The service writes one JSON object per line: `time`, `level`, `svc`, `evt`, plus fields (`src/log.ts`;
  `job_done`, `job_failed`, `route_fallback`, `req`, `shutdown_started`, ...). No audio, transcript, token or key is logged.
  Query: ``{service_name="skjald-api"} | json | evt="job_failed"``.
- **Metrics.** `src/metrics.ts` on `127.0.0.1:9464`, a separate listener from the public port: jobs by status/model/language,
  audio seconds, cost (counter and "today" gauge), queue depth and oldest-queued age, upstream requests and latency by
  status, route fallbacks, HTTP duration by route pattern, worker heartbeat, free bytes under `/data`, build info.
- **Alloy.** On a host with no Alloy, install it as a systemd service, copy `alloy.alloy` to `/etc/alloy/config.alloy`, fill
  `/etc/default/alloy` from `alloy.env.example`, add the `alloy` user to the `docker` group. On a host that already
  runs Maskin's Alloy, do **not** run a second one: add only pipeline 3 (SKJALD) to the existing config.
  Run Alloy on the host, not in a container: the metrics port is published on the host's loopback.
- **Alerts.** `alerts/skjald-cloud.yaml` (11 rules). Grafana Cloud cannot read files: substitute the four
  placeholders in its header (`envsubst`) and import (Alerting -> Alert rules -> Import, or the provisioning API).
  Validate any change with `python cloud/deploy/observability/validate-alerts.py` (needs `promtool` and PyYAML; CI runs it).

### Alerts and what to do

| Alert | Severity | Means | First action |
|---|---|---|---|
| Queue stuck | warning | oldest queued job older than 20 min for 10 min | Log: `evt=~"job_.*"`. Busy with one long recording, or worker dead. |
| Worker stalled | page | process answers, loop neither polls nor runs a job | Restart `skjald-api` in Coolify (requeues jobs whose audio is on disk). |
| Failure rate | warning | over 20% of the last hour's jobs failed (at least 5 jobs) | `evt="job_failed"` shows the first 500 characters of each error. |
| Cost 80% / limit | warning / page | today's spend against `DAILY_COST_LIMIT_USD` | See "Cost alarm". |
| Upstream errors | warning | over 25% of requests to an upstream were 5xx/429/timeout | status.openrouter.ai; check model ids. |
| Upstream auth | page | a 401/402/403 from the upstream | Key invalid or out of credit. "Rotate the OpenRouter key". |
| Disk low / critical | warning / page | under 20% / 10% free where `/data` lives | `docker system df`; `docker image prune -a` (Coolify keeps old images). Never touch `pgdata` by hand. |
| Metrics unreachable | page | the scrape target is down | Container down, or Alloy cannot reach `127.0.0.1:9464`. |
| Logs not shipping | warning | Alloy delivered nothing to Loki for 30 min | `journalctl -u alloy`; a 401 is usually crossed usernames. |

Reading the rules honestly: metric-derived rules say `noDataState: OK` and clear on an empty series; the two
`NoData` rules (unreachable, logs) are the safety nets for a vanished source. `test/ops.test.ts` fails if an alert names
a `skjald_*` series the service does not expose, so a renamed metric breaks a test, not an alert. **It cannot tell you
that Grafana receives anything.** After importing, make one fire: temporarily set `DAILY_COST_LIMIT_USD=0.0001`, deploy,
run the smoke test, and watch the 80% and limit alerts reach the contact point; then put the real value back.

### Cost alarm

Two layers. (1) The service itself: once `daily_cost` for the UTC day reaches `DAILY_COST_LIMIT_USD`, `POST /v1/jobs` answers
`503 {code:"capacity"}` with `Retry-After` until midnight UTC; running jobs finish and still count. (2) Grafana: 80% warns, 100% pages.
When it fires: look at `skjald_cost_usd_total` by model/language and the OpenRouter dashboard for the same day; decide
whether it is growth (raise the limit in Coolify and redeploy) or abuse (find the install, `DELETE FROM installs WHERE id = '<uuid>'`,
which cascades to its usage and entitlement binding, and the token stops working; its jobs have no foreign key and simply expire after 24 h, or delete them by `install_id`). The limit and the alert read the same number
(`skjald_cost_usd_today` is the `daily_cost` row), which can differ from OpenRouter's invoice by the cost of jobs that failed
before reporting usage.

## Backup and restore

What matters, in order: `installs`, `entitlements` (the one-subscription-one-install binding), `usage` (quota already spent) and
`daily_cost`. **Losing these** gives every install a fresh trial and lets a subscription be rebound. **Not in the dump:** the rows that hold meeting content. The script
passes `--exclude-table-data=jobs --exclude-table-data=sync_objects --exclude-table-data=sync_state`, so a dump never
contains a job's `transcript`, `outcome` or `request`, the synced content in `sync_objects` (ciphertext), or the
wrapped data keys in `sync_state`. Results expire after
24 h anyway and the app is told to delete them after pickup; losing the job rows costs the people with a job in flight one
re-upload, and the tables' schemas stay in the dump. `sync_plans` and `devices` stay in it too: they hold no meeting
content. Both sync tables are empty while `SYNC_ENABLED=0`, so nothing changes in the dump until sync is turned on; the
exclusion is what keeps the promise after that. Audio in `/data` is deleted by the service as soon as transcription ends; the `audio` volume needs no backup.

Setup, once, on the host:

- **age and rclone**, both installed as single binaries.
- **/etc/skjald/backup-age.pub** holds an age public key. Make the pair with **age-keygen** and keep the private key
  off this host (a password manager, not the box): a key that lives beside the dump decrypts it for anyone who
  reaches the host, which is exactly what an off-host copy exists to survive.
- **/etc/skjald/rclone.conf** describes an S3-compatible remote to the EU bucket (Cloudflare R2, jurisdiction EU) and
  the cron line names it in **RCLONE_REMOTE**. A write-only key is enough for the nightly run; the restore test reads,
  so it runs from a machine holding a read key, or the key is widened for the few minutes the test takes.
- A lifecycle rule on the bucket deletes objects after 14 days, as a second guard beside the script's own.

```bash
# nightly, on the host (cron): dump without meeting content, encrypt with age, copy off the host, keep 14 days both places
0 3 * * *  RCLONE_REMOTE=skjald-r2:skjald-backups /opt/skjald/backup-pg.sh >> /var/log/skjald-backup.log 2>&1

# prove the newest dump is readable and complete; drops its scratch database afterwards
AGE_KEY_FILE=/path/to/backup-age.key /opt/skjald/restore-test.sh
```

The script fails rather than writing anything it cannot encrypt or copy: no age, no key, no **RCLONE_REMOTE** or no
running **skjald-db** each stop it before a dump is taken. The plain dump is deleted the moment the encrypted file
exists, so the only things on disk are encrypted, and the copy that survives the host is off it.

The restore test restores into a scratch database and compares **installs**, **entitlements**, **usage** and
**daily_cost** with the live database: a table that has rows live but comes back empty stops it, and a quiet database
passes. It stops if **jobs**, **sync_objects** or **sync_state** came back with rows (a dump from before the exclusion).
A dump written before the sync tables existed has no such table, which the test reports and does not fail on.

Real restore after losing the database: stop **skjald-api** in Coolify, decrypt the newest dump with the private key,
then restore over an empty database (**drop and recreate** the app database, or **pg_restore --clean --if-exists**),
and start **skjald-api**.

`<skjald-db container>`: both scripts find it by the compose service label and the Coolify app name (**SKJALD_APP_NAME**, default **skjald-cloud-staging**), because the host also runs a preview stack with its own **skjald-db**; Coolify's container names change every deploy.
Docker volume snapshots of `pgdata` are a second, coarser option; `pg_dump` is the one a major-version upgrade can use.

## Rollback

- **Bad deploy (the new container never turns healthy):** Coolify keeps routing to the old one and the deploy fails; nothing to do but fix and redeploy.
- **Bad deploy that went live:** Coolify -> the resource -> Deployments -> an earlier successful one -> Redeploy. Or `git revert` and run
  Cloud Deploy. Migrations are append-only and additive, so the previous image runs against the migrated schema; a migration that drops
  or renames something would break that, so check `src/db.ts` before rolling back across one.
- **A stop mid-job is safe:** SIGTERM turns `/ready` to 503, stops uploads, gives the jobs `SHUTDOWN_GRACE_SECONDS`, then puts each one still running back in the queue (the same `INSTANCE_ID` picks them up on the next start)
  with its audio (`job_requeued_on_shutdown` in the log). Only a job already writing its outcome (audio gone) is failed on the next start,
  with "The service restarted while writing"; the app should resubmit.

## Rotate secrets

### Rotate the OpenRouter key

1. On OpenRouter, create a **new** key (same limit). 2. Coolify: change `OPENROUTER_API_KEY`, Redeploy. 3. Run the smoke test.
4. Delete the old key on OpenRouter. In-flight jobs at the restart are requeued, so no job is lost. If the old key leaked, do step 4 first
and accept a few minutes of failing jobs (the Upstream auth alert will tell you it works).

### Rotate the static app keys (`API_KEYS`)

List both: `skjald:<new>,skjald-old:<old>`, redeploy, move the testers, then remove the old entry and redeploy.

### Install tokens

They are stored only as SHA-256 hashes and returned once, so there is nothing to rotate or re-issue. To cut one install off:
`DELETE FROM installs WHERE id = '<uuid>'` (cascades to usage and entitlement; its jobs expire on their own); the app's next call gets 401 and it registers a new install
(with a new trial: the per-IP limit is the only brake). To cut off everyone, delete all rows from `installs`: subscribers re-send their
transaction and rebind; usage counters restart.
`IP_HASH_SALT` and `POSTGRES_PASSWORD`: change the variable and redeploy; for the Postgres password also run
`ALTER USER skjald PASSWORD '<new>'` first, since the data volume keeps the old one.

## The Danish model for design partners
hviske's weights are CC BY-NC 4.0, cleared for the design partners and not the public, so the app downloads them from here and not from
a public mirror. Only a signed-in account whose email is in `HVISKE_ALLOWED_EMAILS` gets them (`routes/models.ts`).
1. Get the files from Hugging Face's gated `syvai/hviske-v5-tiny` repo (the `onnx/` export plus the tokenizer and config files) into
   `HVISKE_MODEL_HOST_DIR` on the host: `encoder.onnx`, `encoder.onnx.data`, `decoder.int8.onnx`, `mel_filters.npy`, `tokenizer.json`,
   `config.json`, `generation_config.json` (about 740 MB).
2. `scripts/hviske-manifest.sh /opt/skjald/hviske` writes `manifest.json` with each file's size and SHA-256.
3. Set `HVISKE_ALLOWED_EMAILS` in Coolify and redeploy. Check: sign in as a listed account, `GET /v1/models/hviske` is 200; a
   non-listed account gets 403 `not_allowed`; with the folder empty it is 503, and with `HVISKE_MODEL_DIR` unset 404.
An account that signed in with Apple's hidden address has a relay email that will not match the list: have partners sign in with an
emailed code, or add the relay address.

## Danish transcription on our own host (dormant)

> **LICENCE: design partners only.** hviske's weights are CC BY-NC 4.0. syv.ai cleared them for named design partners; NOT for general
> subscribers. Only accounts listed in `HVISKE_CLOUD_ALLOWED_ACCOUNTS` (named partners) use it; every other account, paying or not, keeps
> the existing speech-to-text path. Offering it beyond partners needs syv.ai's agreement first. Nothing in this section has been deployed.

What it is: with `HVISKE_CLOUD_ENABLED=1`, a Danish job (`language` `da`, or `auto` detected as Danish) of an allow-listed account has its chunks
transcribed by hviske in a child process on this host instead of OpenRouter's speech-to-text. Chunking (30 s, 2 s overlap), `stitch.ts`, word
accounting, diarization, vocabulary, cancellation, timeouts and the 24 h purge are the same code. If the model errors, times out or is not
running, the chunk goes to the general provider and the job's result says which engine heard it (`transcription.engine`, contract-v3.md). A job
never fails because of it. The outcome step is unchanged (chat model through OpenRouter). Other languages never touch it.

**How it runs: one implementation.** `cloud/hviske-worker` is a ~100-line Rust program on `skjald-core`'s `HviskeModel`, the code the apps run
on-device, behind a JSON-lines protocol on stdin/stdout (no port, no network, nothing to authenticate). A Node port on onnxruntime-node would be a
second copy of the log-mel frontend and the decoder loop to keep in step; Python would add a runtime to the image. The cost is a Rust build
step and a second binary in the image (see below). Build: `cargo build --release -p hviske-worker` (the binary downloads ONNX Runtime at build time
through the `ort` crate, as the apps do).

**Not in the image.** `Dockerfile` is unchanged: it carries neither the worker binary nor the weights, so the shipped image cannot run this even
with the flag set. When the owner deploys it for partners, add a Rust build stage that copies `hviske-worker` to `/usr/local/bin` (and the ONNX Runtime shared
library next to it if the build linked it dynamically), and mount the weights read-only.

**Switches** (all off or empty by default, in `docker-compose.prod.yml`, `.env.example` and the tests):

| Variable | Default | Meaning |
|---|---|---|
| `HVISKE_CLOUD_ENABLED` | `0` | Master switch. Anything but `1` and nothing here runs, no query is made, no process is started. |
| `HVISKE_CLOUD_ALLOWED_ACCOUNTS` | empty | Named partner accounts: ids or emails, comma separated, case-insensitive (parsed like `HVISKE_ALLOWED_EMAILS` above). Empty means nobody. There is no wildcard (`*` matches nothing). A job with no account (a static API key) never qualifies. |
| `HVISKE_WEIGHTS_DIR` | unset | A mounted, read-only folder with the seven model files (`encoder.onnx`, `encoder.onnx.data`, `decoder.int8.onnx`, `mel_filters.npy`, `tokenizer.json`, `config.json`, `generation_config.json`). The service never downloads weights from a public address, never copies them, never logs a path inside it. Unset or incomplete: the feature is off and the service says so once in the log. |
| `HVISKE_WORKER_BIN` | `hviske-worker` | The binary. |
| `HVISKE_WORKERS` | `1` | Model processes. Each holds its own copy of the model in memory and runs one chunk at a time. |
| `HVISKE_CHUNK_TIMEOUT_SECONDS` | `120` | A chunk that takes longer kills the process and falls back to the provider. |

This is separate from the design-partner download of the weights (`HVISKE_MODEL_DIR`, `HVISKE_ALLOWED_EMAILS`, above), which serves the files
to the partners' own devices. The weights folder here may be the same host folder, mounted read-only.

**Cost and concurrency.** Measured on one machine (an Intel Mac, ONNX Runtime CPU, the model's default 2 intra-op threads, an 8.3 s Danish clip decoded four times in one process,
release build). **The machine was at a load average of 600 to 860 from other work, so wall-clock numbers are not meaningful and CPU time is inflated by
contention; treat both as pessimistic.** Not measured on linux or on the target host.
- **CPU:** about 0.5 CPU-seconds per audio-second (17.2 CPU-s for 33.3 s of audio, with the load time subtracted), i.e. roughly 30 CPU-minutes per audio hour.
  Wall-clock per 8.3 s chunk was 7 to 9 s under that load; on an idle core it is expected to be well below real time but that was not measured.
- **RAM:** about 0.9 GB resident after loading the model, 1.2 GB peak, **per worker process** (the model files are 0.74 GB). Loading takes 10 to 16 s on that
  machine; the process is started on first use and kept.
- **Concurrency:** one chunk at a time per worker process. A job sends up to `TRANSCRIBE_CONCURRENCY` (3) chunks at once and `WORKER_CONCURRENCY` (3) jobs run at
  once, so up to nine requests can wait on `HVISKE_WORKERS` processes. With the default of 1, Danish jobs are transcribed one chunk after another across all jobs:
  a Danish hour takes its whole processing time on one core's worth of model, and a second Danish job waits behind it. Waiting does not count against
  `HVISKE_CHUNK_TIMEOUT_SECONDS` (it starts when a chunk reaches a worker), and nothing else in the job (heartbeat, cancellation) is blocked. Non-Danish jobs are
  unaffected and keep using the provider. `WORKER_CONCURRENCY` needs no change, but raising it only helps non-Danish jobs; Danish throughput is
  `HVISKE_WORKERS`.
- **Budget:** this does **not** fit inside the current 1 vCPU / 4 GB cap (above), which diarization already fills. Switching it on would need its own
  sizing (at least `HVISKE_WORKERS` x 1.2 GB and a core per worker on top of the existing budget) on a host the owner chooses; no host is named here.
- **Cost:** hviske's own host cost is not metered per job (`cost_usd` adds 0 for those chunks, so `DAILY_COST_LIMIT_USD` does not see it); words are counted
  exactly as for any job (`countWords`).
- **Sanity check:** a real Danish sentence (macOS "Sara" voice, 8.3 s) was transcribed by the built worker with the real weights, correctly except for
  a few words ("at kunne øve følgningen" for "kundeopfølgningen"). That is synthetic speech, not a measure of accuracy on meetings.

Checks once it is enabled for partners: the log has `hviske_cloud_enabled` at start; a listed account's Danish job logs `job_done`
with `transcribedBy: "hviske"`; an unlisted account's does not; `GET /v1/jobs/{id}/result` carries `transcription`; kill the worker binary during
a job and see it finish with `transcribedBy: "provider"`.

## What the owner must set up for push

Push (a notification when a meeting is ready) needs the paid Apple Developer Program and a real device. **It cannot be tested end to end here:** the tests run against a local fake APNs server, so Apple's acceptance of the JWT, the topic and the tokens is unproven until the steps below are done.

- [ ] Apple Developer > Certificates, Identifiers & Profiles > Keys: create a key with **Apple Push Notifications service (APNs)** enabled; download the `.p8` once (Apple shows it only once). Note its **Key ID**.
- [ ] Note the **Team ID** (Membership details).
- [ ] The App ID `skjald.vaerksted.ai` has the **Push Notifications** capability (and the app target has it in Signing & Capabilities, adding `aps-environment` to the entitlements). A free Personal Team cannot do this.
- [ ] Set in Coolify (secrets): `APNS_KEY_P8` (the PEM text, or a path to a mounted file), `APNS_KEY_ID`, `APNS_TEAM_ID`; `APNS_TOPIC` stays `skjald.vaerksted.ai` (the app's bundle id) unless the bundle id changes. Unset `APNS_KEY_P8`: push is off and the log says `push_disabled` once.
- [ ] Sandbox vs production: a device token only works against its own APNs environment. Debug and Xcode-installed builds get **development** (sandbox) tokens; TestFlight and App Store builds get **production** tokens. The app sends `environment` with the token and the service picks `api.sandbox.push.apple.com` or `api.push.apple.com` from it. A token sent to the wrong one comes back `BadDeviceToken` and is deleted.
- [ ] Smoke test: sign in on a device, let the app register its token, finish a cloud job with the app in the background, see the notification; check `skjald_push_total{result="sent"}` and no `push_failed` lines.
- [ ] Notifications never contain transcript, title or outcome text (only "Your meeting is ready" and a job id); the app fetches the rest itself.

## What the owner must set up for Sign in with Apple revocation

Apple requires that deleting an account also revokes the Sign in with Apple link. The service does it with Apple's REST API; **this is unverified against real Apple** until the test below passes.

- [ ] Apple Developer > Certificates, Identifiers & Profiles > Keys > **+**: enable **Sign in with Apple**, Configure, choose the primary App ID `skjald.vaerksted.ai`. Note the **Key ID**; download the `.p8` once.
- [ ] Note the **Team ID**.
- [ ] `openssl rand -hex 32` for `TOKEN_ENCRYPTION_KEY` (keep a copy: losing it makes stored tokens unusable, so those accounts' links cannot be revoked).
- [ ] Set in Coolify (secrets): `APPLE_SIGNIN_KEY_P8` (PEM text or a mounted path), `APPLE_SIGNIN_KEY_ID`, `APPLE_TEAM_ID`, `TOKEN_ENCRYPTION_KEY`. If `TOKEN_ENCRYPTION_KEY` is unset the service stores no refresh token and logs `apple_refresh_token_not_stored` once.
- [ ] Sign in with Google: set `GOOGLE_CLIENT_IDS` (comma separated) to the OAuth client ids the apps sign in with: the **Desktop app** client (`SKJALD_GOOGLE_CLIENT_ID`, desktop build) and the **iOS** client (`SKJALD_GOOGLE_IOS_CLIENT_ID`). Both need the `openid` and `email` scopes on the consent screen (not sensitive, no review). Unset: `POST /v1/auth/google` refuses every token.
- [ ] Test with a real Apple ID and a paid-team build (the capability is not available on a free Personal Team): sign in with Apple on a device, delete the account in Settings > Skjald Cloud, then check iPhone Settings > [your name] > Sign in with Apple (Password & Security) no longer lists Skjald. Logs: `apple_revoke_ok` (good) or `apple_token_exchange_failed` / `apple_revoke_failed` (check the key id, team id and bundle id; Apple's authorization code is single use and lasts about 5 minutes).
- [ ] Only sessions created by an app build that sends the authorization code can be revoked; older sessions and email-only accounts skip it.

## Before telling users it is live

- [ ] Everything under "First-deploy checklist", with the alert fired on purpose and a restore tried.
- [ ] The sandbox StoreKit test passed on a real device, including the 409 for a second install and a lapse back to `none`.
- [ ] One 30 to 60 minute multi-speaker recording went through end to end (accuracy against local Whisper, join quality). Never done with real speech.
- [ ] A > 100 MB upload from a phone on cellular reached the service through the real domain.
- [ ] `APPLE_APP_ID` set and a production-environment transaction verified (TestFlight uses sandbox; production needs the live app).
- [ ] `APPLE_ALLOW_SANDBOX` decided (leave `true` through App Review).
- [ ] Privacy policy and Terms URLs are real (`components/settings/plan.ts` still has placeholders) and say audio goes to OpenRouter and its providers.
- [ ] `ENABLE_SKJALD_CLOUD` flipped in an app build only after all of this, and `BACKEND_AVAILABLE` in `cloud_processing.rs` matches reality.
- [ ] Someone is on the contact point and knows which alerts are "page".
- [ ] Push set up (see "What the owner must set up for push").
- [ ] You tried stopping `skjald-api` during a job and saw it requeue.

## What I could not verify

- **The image was never built.** No Docker daemon was reachable (OrbStack is installed but its engine refused connections even after a restart),
  so `docker build`, `docker compose up`, the `HEALTHCHECK`, the `node` user's write access to the `/data` volume, and the `ffmpeg` apt layer are unproven.
  What was checked instead: `docker compose config` parses `docker-compose.prod.yml` and fails on a missing required variable; the same steps as
  the Dockerfile (`pnpm install --frozen-lockfile --ignore-scripts`, `pnpm build`, `pnpm prune --prod`) were run in a scratch directory and the pruned
  `dist/index.js` served `/health`, `/ready`, the loopback `/metrics`, a full install -> upload -> job -> result cycle against the real OpenRouter, and
  exited 0 within 1 s of SIGTERM. `cloud-ci.yml`'s `docker-build` job is the first real build: expect to fix something there.
- **Coolify specifics.** Whether Coolify keeps the `127.0.0.1:` port prefix, applies the `:?` required-variable syntax in its UI, honours `stop_grace_period`,
  and names the bind mount as expected. Maskin's compose relies on the same loopback publish (verified there), the rest is unconfirmed.
- **The resource limits.** Whether Coolify passes `deploy.resources.limits` and `memswap_limit` through to the containers, and which process the kernel
  kills when the API container hits its memory limit (the diarization child, as expected, or the API). Neither was run: check `docker stats` and
  `docker inspect` on the first staging deploy.
- **`pnpm install` as pnpm 11 on Linux** may refuse dependency build scripts. `pnpm-workspace.yaml` now allows the Linux embedded-Postgres builds
  and the Docker build skips scripts, but CI's `pnpm install` is untested.
- **Alloy and Grafana.** `alloy validate` (v1.19.0) and `promtool` (2.55.1) accept the files, and the alert validator passes. That proves syntax. Nothing was
  shipped to Grafana Cloud, no alert was imported or fired, and `alloy.alloy`'s label choices (`job`, `service_name`) are unconfirmed against a live Loki.
- **The graceful drain with a real long job.** Covered by a test with a fake upstream that never answers and by an idle SIGTERM; not by killing a real
  multi-minute transcription.
- **`backup-pg.sh` and the restore commands** were not run.
- **Capacity.** Memory, CPU, upload throughput through Traefik, and how many concurrent jobs one instance carries are all unmeasured.
- **`prom-client` 15.1.3** is marked deprecated on npm in favour of `@prometheus-io/client` (0.x). It is stable and widely used; revisit later.
- The GitHub Actions workflows were parsed as YAML only; they have never run, and the secrets they name do not exist.


## EU only startup check

With `NODE_ENV=production` the service checks its configuration before it listens and exits (non-zero, `unsafe_production_config` in the log) when:

- any language route, including `default`, is `openrouter`. This code cannot pin OpenRouter's transcription call to the EU or to zero retention (the chat call's `zdr` / `deny` / `only` controls are not sent on it, and we do not assume OpenRouter honours them there). Set `TRANSCRIBE_ROUTES` with a `default` route and one per language of `provider: "azure-speech"` (resource in `westeurope`, `northeurope` or `swedencentral`) or `openai-compatible` (your own worker). The service cannot see where an Azure resource or your worker lives: that is on the operator.
- `OUTCOME_BEDROCK_MODEL_ID` is unset. The write-up must go to Bedrock with an `eu.` inference profile (`BEDROCK_API_KEY`, `BEDROCK_REGION` starting `eu-`). The OpenRouter chat path has no EU pinning, so a provider list is not accepted as an equivalent.
- `IP_HASH_SALT` is empty, the default or under 16 characters.

`ALLOW_NON_EU_PROCESSING=1` turns the first two into logged warnings (`non_eu_processing`) for a deliberate non-EU deployment; the salt check never relaxes. Staging and development are not checked. Do not describe the service as EU only unless this flag is unset and the check passes.
