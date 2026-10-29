# Google Calendar Integration — Setup Requirements

Phase 4 of speaker diarization (attendee-name suggestions from Google Calendar) requires
a one-time Google Cloud Console setup before it can be tested or used. None of this is
achievable from the codebase alone — it must be done manually in Google's console.

## 1. Create a Google Cloud OAuth client

1. Go to [Google Cloud Console](https://console.cloud.google.com/) → create or select a project.
2. Enable the **Google Calendar API** for that project (APIs & Services → Library).
3. Configure the **OAuth consent screen** (APIs & Services → OAuth consent screen):
   - User type: External (unless you have a Google Workspace org for Internal).
   - Add the Calendar read-only scope (see below).
   - Add your own Google account under **Test users** — while the app is in "Testing"
     publishing status, only listed test users (up to 100) can complete the OAuth flow,
     and unlisted accounts will be rejected by Google.
4. Create credentials (APIs & Services → Credentials → Create Credentials → OAuth client ID):
   - Application type: **Desktop app**. This matters — Google's loopback-redirect flow
     (`http://127.0.0.1:<port>/callback` on an OS-assigned port) is only permitted for
     this client type, and no redirect URIs need to be pre-registered for it.
   - Note the generated **Client ID** and **Client Secret**. Google still requires the
     client secret in the token-exchange/refresh calls for Desktop-app clients even
     though the flow uses PKCE and is a public/installed client.

## 2. Required scope

The app requests exactly one, read-only scope:

```
https://www.googleapis.com/auth/calendar.events.readonly
```

(defined in `frontend/src-tauri/src/calendar/oauth.rs::CALENDAR_SCOPE`). It only ever
reads event titles, times, and attendees — it never writes to the calendar.

## 3. Environment variables

The app needs these when
connecting or refreshing a token (they are not stored in app settings):

| Variable | Value |
|---|---|
| `SKJALD_GOOGLE_CLIENT_ID` | OAuth client ID from step 1 |
| `SKJALD_GOOGLE_CLIENT_SECRET` | OAuth client secret from step 1 |

For `pnpm tauri:dev` or `cargo run` the app reads the variables from the environment it is
launched from. **A release build must have them compiled in**, because an app opened from Finder
or the Start menu has no shell environment. `frontend/src-tauri/build.rs` bakes them in at build
time, from the build environment (CI secrets) or from the gitignored file
`frontend/src-tauri/desktop-secrets.env`:

```
SKJALD_GOOGLE_CLIENT_ID=<id>.apps.googleusercontent.com
SKJALD_GOOGLE_CLIENT_SECRET=<secret>
SKJALD_MICROSOFT_CLIENT_ID=<application (client) id>
```

The build log prints one line per key saying whether it was set (never the value). After
creating or editing the file, run `touch frontend/src-tauri/build.rs` so the next build picks it up.
CI reads repo secrets with the same three names (`build.yml`, `build-macos.yml`, `build-windows.yml`).
Google's desktop secret ends up inside the app: Google treats it as non-confidential for installed
apps, and the sign-in uses PKCE. iPhone builds use `ios-secrets.env` instead (see below).

For a dev run, set both in the environment the app is launched from. Windows PowerShell example:

```powershell
$env:SKJALD_GOOGLE_CLIENT_ID = "your-client-id.apps.googleusercontent.com"
$env:SKJALD_GOOGLE_CLIENT_SECRET = "your-client-secret"
./clean_run_windows.bat
```

If either is unset, connecting surfaces a descriptive error
("Google Calendar isn't configured (missing SKJALD_GOOGLE_CLIENT_ID environment variable).")
rather than failing silently.

## 4. Testing the flow

1. Launch the app with both env vars set.
2. Settings → Integrations → Calendar → **Connect**.
3. Confirm the system browser opens Google's consent screen and, after granting access,
   the app shows "Connected as `<email>`".
4. Record a short meeting while a calendar event covering that time window (with
   attendees) exists on the connected calendar's primary calendar.
5. Open that meeting's details — a calendar icon should appear next to non-"Me" speaker
   badges; clicking it lists the matched event's attendees.

## Known limitations (by design, not a bug)

- **Testing-mode warning / 100-user cap**: until the OAuth consent screen passes Google's
  full verification (can take 5+ weeks), only accounts added as test users can connect,
  and they'll see an "unverified app" warning during consent — click through it.
- **Google Calendar only in this doc** — see [MICROSOFT_CALENDAR_SETUP.md](MICROSOFT_CALENDAR_SETUP.md) for the separate, independently-connectable Microsoft Outlook/365 Calendar integration.
- **Nothing is cached or persisted** — event/attendee data is fetched live each time a
  meeting's details are opened, and discarded when the view closes (unless a suggested
  name is applied to a speaker, which just calls the existing rename path).
- **Primary calendar only** — events are looked up on the connected account's `primary`
  calendar; secondary/shared calendars aren't queried.

## The native iPhone app (`skjald-ios`)

The SwiftUI app signs in with `ASWebAuthenticationSession` and the same Rust core code
(`skjald-core/src/calendar`). It has **no client secret**: it needs Google's **iOS** OAuth client type,
not the "Desktop app" one above, and that client is registered against the app's bundle id
(`skjald.vaerksted.ai`, the same id the Tauri iOS app used, so its existing iOS client works). Put its id in
`frontend/src-tauri/ios-secrets.env` (gitignored, the file the Tauri iOS build already reads):

```
SKJALD_GOOGLE_IOS_CLIENT_ID=<id>.apps.googleusercontent.com
```

`skjald-ios/scripts/write-calendar-client-ids.sh` (a post-build phase) copies it into the built
`Info.plist`; nothing is committed. Without it Settings shows the Connect row and fails with "Google
Calendar isn't available in this version of Skjald.", as the Tauri app does.
