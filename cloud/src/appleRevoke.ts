import { createCipheriv, createDecipheriv, createPrivateKey, createSign, randomBytes, type KeyObject } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import type { Config } from "./config.js";
import { log } from "./log.js";

/**
 * Sign in with Apple, the account-deletion half: the authorization code from the iOS sheet is exchanged for a refresh token
 * (POST /auth/token), kept AES-256-GCM encrypted, and revoked (POST /auth/revoke) when the account is deleted.
 * Nothing here ever logs a code, a token, a secret or a key. UNVERIFIED against real Apple until the owner's device test (cloud/docs/DEPLOY.md).
 */
export const APPLE_AUTH_BASE = "https://appleid.apple.com";
const TIMEOUT_MS = 8_000;
const SECRET_TTL_S = 3600; // Apple allows up to 15777000 (6 months)

export interface AppleTokenClient {
  /** Exchanges the single-use authorization code for a refresh token. Throws on any failure. */
  exchangeCode(code: string): Promise<string>;
  /** Revokes a refresh token. Throws on any failure. */
  revoke(refreshToken: string): Promise<void>;
}

export interface AppleTokenSettings {
  keyP8: string; // PEM text (literal \n allowed) or a path to the .p8
  keyId: string;
  teamId: string;
  clientId: string; // the bundle id
  baseUrl?: string; // tests: a local server
  fetch?: typeof fetch;
}

const b64url = (b: Buffer | string) => Buffer.from(b).toString("base64url");

function loadKey(keyP8: string): KeyObject {
  const text = keyP8.includes("BEGIN") ? keyP8.replace(/\\n/g, "\n") : existsSync(keyP8) ? readFileSync(keyP8, "utf8") : keyP8;
  return createPrivateKey(text);
}

/** The client secret: an ES256 JWT {alg, kid} . {iss: team, iat, exp, aud: appleid, sub: client id}. */
export function appleClientSecret(key: KeyObject, s: Pick<AppleTokenSettings, "keyId" | "teamId" | "clientId">, nowMs = Date.now()): string {
  const iat = Math.floor(nowMs / 1000);
  const input = `${b64url(JSON.stringify({ alg: "ES256", kid: s.keyId }))}.${b64url(JSON.stringify({ iss: s.teamId, iat, exp: iat + SECRET_TTL_S, aud: APPLE_AUTH_BASE, sub: s.clientId }))}`;
  const sig = createSign("SHA256").update(input).sign({ key, dsaEncoding: "ieee-p1363" });
  return `${input}.${b64url(sig)}`;
}

export class HttpAppleTokenClient implements AppleTokenClient {
  private key: KeyObject;
  private f: typeof fetch;
  private base: string;
  constructor(private s: AppleTokenSettings, private now: () => number = Date.now) {
    this.key = loadKey(s.keyP8);
    this.f = s.fetch ?? fetch;
    this.base = (s.baseUrl ?? APPLE_AUTH_BASE).replace(/\/$/, "");
  }

  private async post(path: string, fields: Record<string, string>): Promise<Response> {
    const body = new URLSearchParams({ client_id: this.s.clientId, client_secret: appleClientSecret(this.key, this.s, this.now()), ...fields });
    const res = await this.f(`${this.base}${path}`, {
      method: "POST",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body,
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    if (!res.ok) throw new Error(`apple ${path} answered ${res.status}`);
    return res;
  }

  async exchangeCode(code: string): Promise<string> {
    const res = await this.post("/auth/token", { code, grant_type: "authorization_code" });
    const json = (await res.json().catch(() => null)) as { refresh_token?: unknown } | null;
    if (!json || typeof json.refresh_token !== "string" || !json.refresh_token) throw new Error("apple answered without a refresh token");
    return json.refresh_token;
  }

  async revoke(refreshToken: string): Promise<void> {
    await this.post("/auth/revoke", { token: refreshToken, token_type_hint: "refresh_token" });
  }
}

/** TOKEN_ENCRYPTION_KEY: 32 bytes as 64 hex chars or base64. Null when unset or not 32 bytes. */
export function parseEncryptionKey(raw: string | undefined): Buffer | null {
  const v = raw?.trim();
  if (!v) return null;
  const b = /^[0-9a-fA-F]{64}$/.test(v) ? Buffer.from(v, "hex") : Buffer.from(v, "base64");
  return b.length === 32 ? b : null;
}

/** AES-256-GCM. Stored as "v1.<iv>.<tag>.<ciphertext>" (base64url). */
export function encryptToken(key: Buffer, plain: string): string {
  const iv = randomBytes(12);
  const c = createCipheriv("aes-256-gcm", key, iv);
  const ct = Buffer.concat([c.update(plain, "utf8"), c.final()]);
  return ["v1", b64url(iv), b64url(c.getAuthTag()), b64url(ct)].join(".");
}

export function decryptToken(key: Buffer, stored: string): string {
  const [v, iv, tag, ct] = stored.split(".");
  if (v !== "v1" || !iv || !tag || !ct) throw new Error("unknown token format");
  const d = createDecipheriv("aes-256-gcm", key, Buffer.from(iv, "base64url"));
  d.setAuthTag(Buffer.from(tag, "base64url"));
  return Buffer.concat([d.update(Buffer.from(ct, "base64url")), d.final()]).toString("utf8");
}

export interface AppleRevocation {
  client: AppleTokenClient;
  key: Buffer;
}

let warnedNoKey = false;

/**
 * What the routes use. `client` is null unless APPLE_SIGNIN_KEY_P8, _KEY_ID and APPLE_TEAM_ID are set; `key` is null without a valid
 * TOKEN_ENCRYPTION_KEY, in which case no refresh token is ever stored (logged once). An injected client (tests) wins over the config.
 */
export function buildAppleRevocation(cfg: Config, injected?: AppleTokenClient): { client: AppleTokenClient | null; key: Buffer | null } {
  const key = parseEncryptionKey(cfg.TOKEN_ENCRYPTION_KEY);
  let client = injected ?? null;
  if (!client && cfg.APPLE_SIGNIN_KEY_P8 && cfg.APPLE_SIGNIN_KEY_ID && cfg.APPLE_TEAM_ID) {
    try {
      client = new HttpAppleTokenClient({ keyP8: cfg.APPLE_SIGNIN_KEY_P8, keyId: cfg.APPLE_SIGNIN_KEY_ID, teamId: cfg.APPLE_TEAM_ID, clientId: cfg.APPLE_BUNDLE_ID });
    } catch (e) {
      log("error", "apple_signin_key_unusable", { error: (e as Error).message });
    }
  }
  if (client && !key && !warnedNoKey) {
    warnedNoKey = true;
    log("warn", "apple_refresh_token_not_stored", { reason: "TOKEN_ENCRYPTION_KEY unset or not 32 bytes; deleting an account will not revoke Sign in with Apple" });
  }
  return { client, key };
}
