import type { OpenAPIHono } from "@hono/zod-openapi";
import type { IncomingMessage } from "node:http";
import type { AuthVars } from "./auth.js";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import type { AppleVerifier } from "./entitlements.js";
import type { AppleIdentityVerifier } from "./appleSignIn.js";
import type { GoogleIdentityVerifier } from "./googleSignIn.js";
import type { AppleTokenClient } from "./appleRevoke.js";
import type { Mailer } from "./mailer.js";
import type { StripeClient } from "./stripe.js";

/** Hono environment for every route. `accountId` is set by the auth middleware for a signed-in account (never for a static key). */
export type Env = { Variables: AuthVars & { accountId?: string }; Bindings: { incoming: IncomingMessage } };
export type App = OpenAPIHono<Env>;

/** What a route module gets. */
export interface Ctx {
  pool: Pool;
  cfg: Config;
  now: () => Date;
  apple: AppleVerifier | null;
  /** Sign in with Apple identity-token verifier (S1). Default: Apple's JWKS. Injected in tests. */
  appleIdentity?: AppleIdentityVerifier;
  /** Sign in with Google ID-token verifier. Default: Google's JWKS and GOOGLE_CLIENT_IDS. Injected in tests. */
  googleIdentity?: GoogleIdentityVerifier;
  /** Sends sign-in codes (S1). Default: Resend when RESEND_API_KEY is set, else the console mailer. */
  mailer?: Mailer;
  /** Apple token exchange / revoke client (account deletion). Default: built from APPLE_SIGNIN_* config, or none. Injected in tests. */
  appleTokens?: AppleTokenClient;
  /** Stripe client (card payments from a Mac or the web). Default: built from STRIPE_SECRET_KEY, or none. Injected in tests. */
  stripe?: StripeClient;
}
