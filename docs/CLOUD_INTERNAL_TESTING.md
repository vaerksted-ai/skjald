# Skjald Cloud: internal testing

How to try cloud processing yourself, on the Mac and on an iPhone, before there is a deployed
service. Everything here is for people on the team. Real customers never see an address field.

## What you can and cannot test

| | |
|---|---|
| Mac and iPhone: record, import, re-transcribe in cloud mode, the outcome, failure screens | yes |
| The free trial (30 minutes by default) and the "needs a plan" screen | yes |
| A beta key (no plan, no quota) | yes |
| Buying the plan | **no** on Mac (no payment route). On iPhone only against Xcode's local StoreKit file, and the service cannot verify that: Apple verification is not configured on a dev service |
| Renewals, refunds, cancellations | no: the service does not hear about them yet |

## 1. Run the service (once, on a Mac)

From `cloud/` on the cloud branch. No Docker needed.

```bash
node scripts/dev-db.mjs &                       # a throwaway Postgres on :54340
cp .env.example .env                            # then edit: OPENROUTER_API_KEY, and
#   DATABASE_URL=postgres://t:t@localhost:54340/skjald
#   API_KEYS=skjald:<any long random string>    # the "beta key" is the part after skjald:
#   TRIAL_WORDS=1000000                         # about 110 hours each, so testing does not run dry
set -a; . ./.env; set +a
pnpm exec tsx src/index.ts                      # listens on :8787
```

Use a spend-limited OpenRouter key. Transcription is about $0.012 per audio hour; the outcome
model is most of the rest.

## 2. The Mac

From `frontend/`:

```bash
./dev-cloud.sh                                   # service at http://localhost:8787
SKJALD_CLOUD_URL=https://cloud.example.com ./dev-cloud.sh   # another service
```

Then **Settings > Skjald Cloud**. Under "Developer: test service":

- **Connect** with the beta key empty: the app registers this install and uses the free trial,
  which is what a customer gets.
- **Connect** with a beta key: no install, no plan, no quota.

Then **Settings > Process on > Cloud**. Now record (it records only: no live captions) or
import a file. After Stop you land on Processing, then the outcome. A new Mac build loses its
macOS permissions (see CLAUDE.md), so re-grant them if recording is silent.

A release build takes the same variables:
`NEXT_PUBLIC_SKJALD_CLOUD=1 NEXT_PUBLIC_SKJALD_CLOUD_DEV=1 SKJALD_CLOUD_URL=... ./build-gpu.sh`.

## 3. The iPhone

The phone must reach the service over **https**: iOS refuses plain http. For a service on your
Mac, a tunnel does it: `cloudflared tunnel --url http://localhost:8787` prints an https address.

Build and install as in CLAUDE.md (iOS Build), with the same three variables in the environment
of `tauri ios build`, `SKJALD_CLOUD_URL` being the https address. Or build without the URL and
type it into the developer panel on the phone. A free Personal Team build expires after 7 days.
The device steps (lock during upload, force quit, airplane mode) are in `docs/DEVICE_TESTING.md`.

## 4. Things worth trying

- Import a short audio file, Cloud on: a meeting appears with a transcript and an outcome.
- Record 2 minutes, Stop: Processing shows sending, transcribing, writing, then the outcome.
- Stop the service mid-job, then use "Transcribe the rest": the whole file is sent again.
- Set `TRIAL_WORDS=100`, restart the service, record 2 minutes: the plan screen appears. A
  wrong beta key gives "not signed in".
- Turn off Wi-Fi after Stop: the recording is kept and the failure screen offers a retry.
- Forget the connection and connect again: a new install, a new trial.

## 5. When something is wrong

- Service: one JSON line per request and per job on its stdout (`job_done` has the cost,
  language and model). `/health`, and metrics on `127.0.0.1:9464`.
- App: run with `RUST_LOG=app_lib::cloud=debug ./dev-cloud.sh`.
- The panel's "Connected as" line says which token kind, which plan and which service.
- Start over: **Forget** in the panel clears the address and token on the device. To remove an
  install on the service too, use **Disconnect and delete my cloud data** on the same page.

## Known limits

No live captions in cloud mode; a force quit cancels an iPhone upload (retry sends it again); the
outcome-ready notification only fires once the app is open; "Write it up again" on an existing
transcript needs a local model. The full list is in the Skjald Cloud bet.
