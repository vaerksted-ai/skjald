# Connect with Maskin: one button

Replaces "copy a URL into Skjald's New webhook form, copy the secret into Maskin" with one tap. Nobody types or sees a
webhook URL or a signing secret.

## The flow

1. Settings > Send to > **Connect with Maskin**. Skjald makes a random `state` and a PKCE `code_verifier`, and opens

   `GET {maskin}/connect/skjald?state=…&code_challenge=…&code_challenge_method=S256&redirect_uri=skjald://connect/maskin`

   in the web sign-in sheet (`ASWebAuthenticationSession`, the one Google and Outlook use).
2. Maskin's page needs a logged-in session (it sends the person through the normal login first), shows which app is
   asking, lets them pick a workspace (only one they can add integrations to) and press **Connect**.
3. On **Connect**, Maskin creates the Skjald integration in that workspace (the same system actor, token and
   `/api/webhooks/skjald/:token` URL as today), generates the signing secret **on the server**, stores it encrypted, sets
   the integration `active`, and mints a one-time code bound to the integration and the `code_challenge`. The page then
   redirects to `skjald://connect/maskin?code=…&state=…` (or `?error=access_denied&state=…` if the person said no).
4. Skjald checks `state` and trades the code:

   `POST {maskin}/api/integrations/skjald/exchange` with `{ "code": "…", "code_verifier": "…" }`
   → `200 { "webhook_url": "https://…/api/webhooks/skjald/<token>", "secret": "…", "workspace_name": "…" }`

   and saves a destination named "Maskin" (outcome text only, not the transcript) with that URL and secret.

## Rules the server has to hold to

- `redirect_uri` is checked against an allowlist containing exactly `skjald://connect/maskin`. Anything else is refused
  before a page is shown.
- The code is single use, expires within 2 minutes, and is stored only as a hash. `exchange` verifies
  `base64url(SHA-256(code_verifier)) == code_challenge` in constant time. A wrong verifier, an unknown, expired or used
  code all give the same `404`.
- The secret is returned **once**, by `exchange`, and never appears in a URL, a log line or an event. It is never in the
  redirect.
- `exchange` takes no API key (the app has none) so it is the one unauthenticated route; rate limit it per IP.
- Connecting again from the same workspace reuses the active Skjald integration and rotates its secret instead of
  adding a row each time (the old `/connect` inserts a new row on every call).
- Manual setup (`/connect` + `/complete` paste) stays as a fallback for Zapier-style use.

## Skjald side

`Sources/Features/Settings/MaskinConnect.swift` (the flow) and `MaskinConnectRules.swift` (PKCE, the URL, the callback
and response checks; tested by `scripts/test-maskin-connect.sh`). The webhook URL Maskin sends back must be `https` and on
Maskin's own host or a subdomain. The `skjald` URL scheme is already declared. Maskin's address is `https://maskin.io`;
set the `maskin.baseURL` user default to point a debug build at staging.

## Not here

The Skjald v2 `outcome.created` / `outcome.updated` events becoming meetings is the other half of the bet ("Skjald v2
webhook setup"); this flow only creates the connection.
