import { createHash } from "node:crypto";
import { createRemoteJWKSet, jwtVerify, type JWTVerifyGetKey } from "jose";

export const APPLE_ISSUER = "https://appleid.apple.com";
export const APPLE_JWKS_URL = "https://appleid.apple.com/auth/keys";

export interface AppleIdentity {
  sub: string;
  email: string | null;
  /** Apple says the address is verified. Only then may it link to an existing email account. */
  emailVerified: boolean;
  /** privaterelay.appleid.com address: stable per app but matches no other account. */
  isPrivateRelay: boolean;
}

export class InvalidIdentityToken extends Error {}

export interface AppleIdentityVerifier {
  verify(identityToken: string, rawNonce: string): Promise<AppleIdentity>;
}

export const sha256Hex = (s: string) => createHash("sha256").update(s).digest("hex");

/**
 * Verifies Sign in with Apple's identity token: RS256 signature against Apple's JWKS, iss, aud (the app's bundle id),
 * exp, and nonce == sha256hex(rawNonce) (the app hashes the nonce it gives Apple). `getKey` is injectable so tests use a local key.
 */
export class JoseAppleIdentityVerifier implements AppleIdentityVerifier {
  private keys: JWTVerifyGetKey;
  constructor(private opts: { bundleId: string; getKey?: JWTVerifyGetKey; now?: () => Date }) {
    this.keys = opts.getKey ?? createRemoteJWKSet(new URL(APPLE_JWKS_URL));
  }
  async verify(identityToken: string, rawNonce: string): Promise<AppleIdentity> {
    let payload;
    try {
      ({ payload } = await jwtVerify(identityToken, this.keys, {
        issuer: APPLE_ISSUER,
        audience: this.opts.bundleId,
        algorithms: ["RS256"],
        currentDate: this.opts.now?.(),
      }));
    } catch {
      throw new InvalidIdentityToken("invalid identity token");
    }
    if (typeof payload.sub !== "string" || !payload.sub) throw new InvalidIdentityToken("no subject");
    if (typeof payload.nonce !== "string" || payload.nonce !== sha256Hex(rawNonce)) throw new InvalidIdentityToken("nonce mismatch");
    const email = typeof payload.email === "string" && payload.email ? payload.email.trim().toLowerCase() : null;
    const flag = (v: unknown) => v === true || v === "true";
    return { sub: payload.sub, email, emailVerified: email !== null && flag(payload.email_verified), isPrivateRelay: flag(payload.is_private_email) || !!email?.endsWith("@privaterelay.appleid.com") };
  }
}
