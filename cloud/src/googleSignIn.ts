import { createRemoteJWKSet, errors, jwtVerify, type JWTVerifyGetKey } from "jose";

export const GOOGLE_ISSUERS = ["https://accounts.google.com", "accounts.google.com"];
export const GOOGLE_JWKS_URL = "https://www.googleapis.com/oauth2/v3/certs";

export interface GoogleIdentity {
  sub: string;
  email: string | null;
  /** Google says the address is verified. Only then may it link to an existing email account. */
  emailVerified: boolean;
}

export class InvalidGoogleToken extends Error {}
/** Google's keys could not be fetched (network, timeout, bad answer): not the caller's fault, so the route says 503, not 401. */
export class GoogleKeysUnavailable extends Error {}

export interface GoogleIdentityVerifier {
  verify(idToken: string, rawNonce: string): Promise<GoogleIdentity>;
}

/**
 * Verifies the ID token Google returns from the app's own OAuth flow (Authorization Code + PKCE): RS256 signature against
 * Google's JWKS, iss, aud (one of the app's OAuth client ids: the Desktop client and the iOS client are different ids),
 * exp, and nonce == the raw nonce the app put in the authorization request (Google echoes it unchanged).
 * `getKey` is injectable so tests use a local key.
 */
export class JoseGoogleIdentityVerifier implements GoogleIdentityVerifier {
  private keys: JWTVerifyGetKey;
  constructor(private opts: { clientIds: string[]; getKey?: JWTVerifyGetKey; now?: () => Date }) {
    this.keys = opts.getKey ?? createRemoteJWKSet(new URL(GOOGLE_JWKS_URL));
  }
  async verify(idToken: string, rawNonce: string): Promise<GoogleIdentity> {
    if (this.opts.clientIds.length === 0) throw new InvalidGoogleToken("google sign-in is not configured");
    let payload;
    try {
      ({ payload } = await jwtVerify(idToken, this.keys, {
        issuer: GOOGLE_ISSUERS,
        audience: this.opts.clientIds,
        algorithms: ["RS256"],
        currentDate: this.opts.now?.(),
      }));
    } catch (e) {
      // Only a failure to GET the JWKS is "unavailable"; every verdict about the token itself (signature, claims, expiry,
      // unknown kid) is one of jose's own error classes and stays "invalid".
      const keysDown = e instanceof errors.JWKSTimeout || !(e instanceof errors.JOSEError) || (e as { code?: string }).code === "ERR_JOSE_GENERIC";
      if (keysDown) throw new GoogleKeysUnavailable("google keys unavailable");
      throw new InvalidGoogleToken("invalid id token");
    }
    if (typeof payload.sub !== "string" || !payload.sub) throw new InvalidGoogleToken("no subject");
    if (typeof payload.nonce !== "string" || payload.nonce !== rawNonce) throw new InvalidGoogleToken("nonce mismatch");
    const email = typeof payload.email === "string" && payload.email ? payload.email.trim().toLowerCase() : null;
    const flag = (v: unknown) => v === true || v === "true";
    return { sub: payload.sub, email, emailVerified: email !== null && flag(payload.email_verified) };
  }
}

/** GOOGLE_CLIENT_IDS is comma separated. */
export const parseClientIds = (raw: string) => raw.split(",").map((s) => s.trim()).filter(Boolean);
