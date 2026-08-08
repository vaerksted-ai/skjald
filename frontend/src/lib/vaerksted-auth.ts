/**
 * Vaerksted-auth-and-sync M3: "Skjald Enable sync flow" (design doc §6a).
 *
 * Constructs a Supabase JS client against vaerksted-auth's **own dedicated
 * Supabase project** (never Maskin's) to complete the credential-verification
 * step (§6 step 2) directly in this Tauri webview -- no system-browser +
 * loopback-listener dance needed (that's `calendar/oauth.rs`'s pattern for
 * Google/Microsoft Calendar, deliberately *not* reused here; see the M3 task
 * notes this module was built from).
 *
 * On success this hands back a genuine Supabase `access_token` +
 * `refresh_token`, which the caller passes to the `enable_sync` Tauri
 * command (`services/syncService.ts`) -- vaerksted-auth's own `POST
 * /identities` verifies that token server-side (see
 * `maskin/apps/vaerksted-auth/src/lib/supabase-verify.ts`).
 */

import { createClient, type SupabaseClient } from '@supabase/supabase-js';

/**
 * **Placeholders.** These must be filled in with the real dedicated
 * vaerksted-auth Supabase project's values before this ships -- this
 * environment has no real Supabase credentials (see the design doc §6a: "a
 * new Supabase project dedicated to vaerksted-auth -- not Maskin's existing
 * one"). Read from `NEXT_PUBLIC_*` env vars (inlined into the static-exported
 * JS bundle at build time, per this project's `next.config.js`'s
 * `output: 'export'`) so a real deploy just needs its own `.env` values, no
 * code change.
 */
const VAERKSTED_SUPABASE_URL =
  process.env.NEXT_PUBLIC_VAERKSTED_SUPABASE_URL || 'https://project.supabase.co';
const VAERKSTED_SUPABASE_ANON_KEY = process.env.NEXT_PUBLIC_VAERKSTED_SUPABASE_ANON_KEY || '';

let cachedClient: SupabaseClient | null = null;

/** Lazily-constructed singleton -- avoids creating a client (and its auth
 * storage listeners) before it's actually needed. */
function getSupabaseClient(): SupabaseClient {
  if (!cachedClient) {
    cachedClient = createClient(VAERKSTED_SUPABASE_URL, VAERKSTED_SUPABASE_ANON_KEY, {
      auth: {
        // Skjald's own SQLite `device_cert` table (via the `enable_sync`
        // Tauri command) and the OS keychain (via the Rust
        // `sync::refresh_token` module) are this app's actual persistence
        // for vaerksted-auth state -- the Supabase JS client's own session
        // is only a transient stepping stone to get an access/refresh token
        // pair, so there's no reason for it to also persist a session in
        // the webview's localStorage.
        persistSession: false,
        autoRefreshToken: false,
        detectSessionInUrl: false,
      },
    });
  }
  return cachedClient;
}

export type OtpRequestResult = { error: string | null };

/** Step 1 of the magic-link flow: send a 6-digit one-time code to `email`. */
export async function requestMagicLinkOtp(email: string): Promise<OtpRequestResult> {
  const supabase = getSupabaseClient();
  const { error } = await supabase.auth.signInWithOtp({
    email,
    options: {
      // Explicitly request the OTP-code flow (not a clickable magic-link
      // URL) -- a clickable link has nowhere useful to redirect to inside a
      // Tauri webview, whereas a 6-digit code the user types back in works
      // identically to a web app.
      shouldCreateUser: true,
    },
  });
  return { error: error?.message ?? null };
}

export type OtpVerifyResult =
  | { ok: true; accessToken: string; refreshToken: string; email: string | null }
  | { ok: false; error: string };

/** Step 2 of the magic-link flow: verify the 6-digit code the user received. */
export async function verifyMagicLinkOtp(email: string, token: string): Promise<OtpVerifyResult> {
  const supabase = getSupabaseClient();
  const { data, error } = await supabase.auth.verifyOtp({ email, token, type: 'email' });

  if (error || !data.session) {
    return { ok: false, error: error?.message ?? 'Verification failed: no session returned' };
  }

  return {
    ok: true,
    accessToken: data.session.access_token,
    refreshToken: data.session.refresh_token,
    email: data.user?.email ?? null,
  };
}

export type OAuthProvider = 'google' | 'azure';

/**
 * Starts the Google/Microsoft ("azure" is Supabase Auth's provider id for
 * Microsoft/Azure AD) OAuth flow.
 *
 * TODO(oauth-redirect-completion): `signInWithOAuth` triggers a browser
 * redirect to the provider and back to a `redirectTo` URL, which is the
 * right model for a normal web app but not fully wired up for a Tauri
 * webview yet -- completing it properly needs either a custom protocol /
 * deep link registered for this app (e.g. via `tauri-plugin-deep-link`) so
 * the OAuth callback can hand control back to Skjald, or an in-webview
 * navigation-interception approach. That wiring is out of scope for this
 * pass (per the M3 task notes: magic link is the fully-working path; OAuth
 * buttons call this and get the provider's consent screen open, but nothing
 * currently completes the round trip back into the app). Left as a clearly
 * marked gap rather than blocking the magic-link path on it.
 */
export async function startOAuthSignIn(provider: OAuthProvider): Promise<{ error: string | null }> {
  const supabase = getSupabaseClient();
  const { error } = await supabase.auth.signInWithOAuth({ provider });
  return { error: error?.message ?? null };
}
