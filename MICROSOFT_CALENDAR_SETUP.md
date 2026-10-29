# Microsoft Outlook Calendar Integration — Setup Requirements

The Microsoft Outlook/365 Calendar fast-follow to Phase 4 (attendee-name suggestions from a
connected calendar) requires a one-time Entra ID (Azure AD) app registration before it can be
tested or used. None of this is achievable from the codebase alone — it must be done manually in
Microsoft's Entra admin center.

## 1. Register an Entra ID app

1. Go to the [Microsoft Entra admin center](https://entra.microsoft.com/) → **App registrations**
   → **New registration**.
2. Supported account types: **Accounts in any organizational directory and personal Microsoft
   accounts** — this matches the app's use of the `common` multi-tenant authority, so both
   work/school and personal (outlook.com, hotmail.com, live.com) accounts can connect.
3. Under **Authentication**, add a platform of type **Mobile and desktop applications**, and add
   the redirect URI `http://localhost` (the bare root, no path, no port — Entra's loopback
   redirect-URI matching ignores the port for a registered bare `http://localhost` value, per
   RFC 8252 §7.3/8.3).
4. This client type is a **public client** — do not generate a client secret. The app never sends
   one; Microsoft's v2.0 auth-code-flow rejects a `client_secret` from a public/native client.
5. Note the generated **Application (client) ID**.
6. Under **API permissions**, add the delegated Microsoft Graph permission `Calendars.Read` (plus
   the standard `openid`, `profile`, `email`, `offline_access` OIDC scopes, which don't need to be
   added explicitly — they're always available to any app). No admin consent is required for
   these by default; each user consents individually the first time they connect.

## 2. Required scopes

The app requests exactly:

```
openid profile email offline_access User.Read Calendars.Read
```

(defined in `frontend/src-tauri/src/calendar/microsoft_oauth.rs::CALENDAR_SCOPES`). `Calendars.Read`
is the only calendar permission — it only ever reads event titles, times, and attendees, never
writes. `User.Read` is used solely to look up the connected account's own email (Graph has no
separate userinfo endpoint like Google's). `offline_access` is required to receive a refresh
token at all.

## 3. Environment variable

The app needs this when connecting or
refreshing a token (it is not stored in app settings):

| Variable | Value |
|---|---|
| `SKJALD_MICROSOFT_CLIENT_ID` | Application (client) ID from step 1 |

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

Unlike Google, there is no client secret to set — public clients don't have one. Windows
PowerShell example:

```powershell
$env:SKJALD_MICROSOFT_CLIENT_ID = "your-application-client-id"
./clean_run_windows.bat
```

If unset, connecting surfaces a descriptive error ("Microsoft Calendar isn't configured (missing
SKJALD_MICROSOFT_CLIENT_ID environment variable).") rather than failing silently.

## 4. Testing the flow

1. Launch the app with the env var set.
2. Settings → Integrations → Calendar → **Microsoft Outlook Calendar** → **Connect**.
3. Confirm the system browser opens `login.microsoftonline.com`'s consent screen — it may show an
   "unverified publisher" warning (personal Microsoft accounts can never reach full "Publisher
   Verified" status for this app registration type; click through it) — and after granting
   access, the app shows "Connected as `<email>`".
4. Test with both a personal Microsoft account and a work/school account, since the `common`
   authority is meant to support both.
5. Record a short meeting while a calendar event covering that time window (with attendees) exists
   on the connected account's default calendar. Open that meeting's details — a calendar icon
   should appear next to non-"Me" speaker badges; clicking it lists the matched event's attendees.

## Known limitations (by design, not a bug)

- **"Unverified publisher" warning**: personal Microsoft accounts can never grant full "Publisher
  Verified" status to this kind of app registration — users will always see this warning and need
  to click through it. This is a structural limitation of the platform, not a missing step.
- **No revoke-on-disconnect**: unlike Google's `/revoke` endpoint, Microsoft's v2.0 endpoint has no
  public per-refresh-token revoke REST call for public clients. Disconnecting in Settings deletes
  the stored tokens locally, but doesn't revoke them on Microsoft's side (they simply expire, or
  can be revoked by the user directly at [account.live.com](https://account.live.com/consent/Manage) /
  the org's admin portal).
- **Nothing is cached or persisted** — event/attendee data is fetched live each time a meeting's
  details are opened, and discarded when the view closes (unless a suggested name is applied to a
  speaker, which just calls the existing rename path).
- **Default calendar only** — events are looked up on the connected account's default calendar;
  secondary/shared calendars aren't queried.
- **Guest attendee names may be patchy**: some attendees (external guests) may lack a `displayName`
  in Graph's response; the app falls back to the local part of their email address in that case.

## The native iPhone app (`skjald-ios`)

The SwiftUI app uses the same application (client) id and a public client with PKCE, like the Tauri
iOS app. Add `skjald://oauth/microsoft` as a redirect URI on the registration's "Mobile and desktop
applications" platform, and put the id in `frontend/src-tauri/ios-secrets.env` (gitignored):

```
SKJALD_MICROSOFT_CLIENT_ID=<application (client) id>
```

`skjald-ios/scripts/write-calendar-client-ids.sh` copies it into the built `Info.plist` before signing.
