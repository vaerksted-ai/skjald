# Skjald web

Skjald in the browser: sign in with an emailed code, record from the microphone or upload a file, send it to Skjald Cloud, read the transcript and summary, export Word and PDF. Built for current Edge and Chrome on Windows 11. A separate app from the Mac and iPhone ones: it shares no code with the Tauri frontend except the pure error rules in `frontend/src/lib/cloudState.ts`.

Status: not released. Nothing public says the web app exists until it is merged, deployed and tested by a person on a Windows 11 laptop.

## Run

```bash
pnpm install
pnpm dev            # http://localhost:3120
pnpm test           # export (Word, PDF, zip), API client, server setting
pnpm build          # tsc + vite build into dist/ (static files, any web server)
```

The server address is a setting, never hard-coded. First one that is set wins:

1. the address typed under Settings (kept in that browser),
2. `server` in `/config.json` next to `index.html` (edit it on the host, no rebuild),
3. `VITE_SKJALD_CLOUD_URL` when the app was built.

With none set the app asks for one.

## What Cloud needs

- `CORS_ALLOWED_ORIGINS` on the Cloud service: the address this app is served from (`https://app.example.com`). Empty means Cloud answers no browser. See `cloud/docs/DEPLOY.md`.
- The microphone only works on `https://` addresses (and `localhost`).

## Behaviour

- The recording is held in the browser until it is sent. Closing the tab asks first. If sending fails, the recording is kept in the page and can be saved to the computer.
- Cloud keeps a result for 24 hours only. The browser keeps the words (not the audio) in IndexedDB and deletes the Cloud copy after pickup.
- Word and PDF are written in the browser (`src/export`), ported from `skjald-core/src/sharing/export.rs`. No document library.

## Not built

System audio from other apps, speaker names, editing the transcript, case-system links, Apple or Google sign-in, plans and payment, installing as an app, Danish interface text, recovery of a recording after a crashed tab.
