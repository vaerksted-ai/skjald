import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { SignJWT, generateKeyPair } from "jose";
import { createVerify, generateKeyPairSync, randomBytes, randomUUID } from "node:crypto";
import http from "node:http";
import type { AddressInfo } from "node:net";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { decryptToken, HttpAppleTokenClient } from "../src/appleRevoke.js";
import { JoseAppleIdentityVerifier, sha256Hex } from "../src/appleSignIn.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";

const PORT = 54410;
const BUNDLE = "skjald.vaerksted.ai";
const KEY_ID = "SIWAKEY123";
const TEAM = "TEAM123456";
const ENC_KEY = randomBytes(32);
const CODE = "c-secret-auth-code-1";
const REFRESH = "r-secret-refresh-token-1";
const device = { platform: "ios", appVersion: "0.5.0" };

let pg: EmbeddedPostgres, pool: Pool, cfgOn: Config, cfgNoKey: Config;
let appOn: ReturnType<typeof createApp>, appNoKey: ReturnType<typeof createApp>;
let fake: http.Server, fakeUrl: string;
let idKey: CryptoKey;
const siwaKp = generateKeyPairSync("ec", { namedCurve: "P-256" });
const siwaPem = siwaKp.privateKey.export({ type: "pkcs8", format: "pem" }) as string;
const received: Array<{ path: string; form: URLSearchParams }> = [];
const respond = new Map<string, { status: number; body?: unknown }>();
const logs: string[] = [];

const makeClient = () => new HttpAppleTokenClient({ keyP8: siwaPem, keyId: KEY_ID, teamId: TEAM, clientId: BUNDLE, baseUrl: fakeUrl });

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-revoke-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  const base = { DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`, OPENROUTER_API_KEY: "x", API_KEYS: "skjald:static-key", DATA_DIR: path.join(dir, "data"), TRUST_PROXY: "true" };
  cfgOn = loadConfig({ ...base, TOKEN_ENCRYPTION_KEY: ENC_KEY.toString("hex") });
  cfgNoKey = loadConfig(base);
  pool = createPool(cfgOn.DATABASE_URL);
  await migrate(pool);
  const kp = await generateKeyPair("RS256");
  idKey = kp.privateKey;
  const appleIdentity = new JoseAppleIdentityVerifier({ bundleId: BUNDLE, getKey: async () => kp.publicKey });
  fake = http.createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", () => {
      received.push({ path: req.url!, form: new URLSearchParams(body) });
      const r = respond.get(req.url!) ?? { status: 200, body: req.url === "/auth/token" ? { refresh_token: REFRESH, access_token: "a" } : {} };
      res.writeHead(r.status, { "content-type": "application/json" });
      res.end(JSON.stringify(r.body ?? {}));
    });
  });
  await new Promise<void>((r) => fake.listen(0, "127.0.0.1", r));
  fakeUrl = `http://127.0.0.1:${(fake.address() as AddressInfo).port}`;
  appOn = createApp(pool, cfgOn, { appleIdentity, apple: null, appleTokens: makeClient() });
  appNoKey = createApp(pool, cfgNoKey, { appleIdentity, apple: null, appleTokens: makeClient() });
  for (const m of ["log", "error"] as const) {
    const orig = console[m];
    vi.spyOn(console, m).mockImplementation((...a) => (logs.push(a.join(" ")), void orig));
  }
}, 120_000);
afterAll(async () => {
  fake?.close();
  await pool?.end();
  await pg?.stop();
});
beforeEach(() => {
  received.length = 0;
  respond.clear();
  logs.length = 0;
});

async function idToken() {
  return new SignJWT({ nonce: sha256Hex("raw-nonce-123") })
    .setProtectedHeader({ alg: "RS256", kid: "k1" })
    .setIssuer("https://appleid.apple.com")
    .setAudience(BUNDLE)
    .setSubject(`apple-${randomUUID()}`)
    .setIssuedAt()
    .setExpirationTime("10m")
    .sign(idKey);
}
const signIn = async (app: typeof appOn, code: string | undefined = CODE) => {
  const res = await app.request("/v1/auth/apple", {
    method: "POST",
    headers: { "content-type": "application/json", "x-forwarded-for": `10.9.${Math.floor(Math.random() * 250)}.${Math.floor(Math.random() * 250)}` },
    body: JSON.stringify({ identityToken: await idToken(), rawNonce: "raw-nonce-123", ...(code ? { authorizationCode: code } : {}), ...device }),
  });
  const json = (await res.json()) as { token: string; account: { id: string } };
  return { status: res.status, ...json };
};
const stored = async (id: string) => (await pool.query("SELECT apple_refresh_token_enc AS t FROM accounts WHERE id = $1", [id])).rows[0]?.t as string | null | undefined;
const del = (app: typeof appOn, token: string) => app.request("/v1/accounts/me", { method: "DELETE", headers: { authorization: `Bearer ${token}` } });
const decodeJwt = (jwt: string) => {
  const [h, p, s] = jwt.split(".");
  return { header: JSON.parse(Buffer.from(h, "base64url").toString()), claims: JSON.parse(Buffer.from(p, "base64url").toString()), input: `${h}.${p}`, sig: Buffer.from(s, "base64url") };
};

describe("Sign in with Apple revocation", () => {
  it("exchanges the code with a correctly signed client secret and stores the token encrypted", async () => {
    const s = await signIn(appOn);
    expect(s.status).toBe(200);
    expect(received).toHaveLength(1);
    const f = received[0];
    expect(f.path).toBe("/auth/token");
    expect(f.form.get("grant_type")).toBe("authorization_code");
    expect(f.form.get("code")).toBe(CODE);
    expect(f.form.get("client_id")).toBe(BUNDLE);
    const jwt = decodeJwt(f.form.get("client_secret")!);
    expect(jwt.header).toEqual({ alg: "ES256", kid: KEY_ID });
    expect(jwt.claims.iss).toBe(TEAM);
    expect(jwt.claims.aud).toBe("https://appleid.apple.com");
    expect(jwt.claims.sub).toBe(BUNDLE);
    expect(jwt.claims.exp - jwt.claims.iat).toBeLessThanOrEqual(15777000);
    expect(jwt.claims.exp).toBeGreaterThan(Math.floor(Date.now() / 1000));
    const ok = createVerify("SHA256").update(jwt.input).verify({ key: siwaKp.publicKey, dsaEncoding: "ieee-p1363" }, jwt.sig);
    expect(ok).toBe(true);

    const enc = await stored(s.account.id);
    expect(enc).toBeTruthy();
    expect(enc).not.toContain(REFRESH);
    expect(decryptToken(ENC_KEY, enc!)).toBe(REFRESH);
    expect(() => decryptToken(randomBytes(32), enc!)).toThrow();
  });

  it("a failed exchange still signs in, stores nothing and logs no secret", async () => {
    respond.set("/auth/token", { status: 400, body: { error: "invalid_grant" } });
    const s = await signIn(appOn);
    expect(s.status).toBe(200);
    expect(s.token).toBeTruthy();
    expect(await stored(s.account.id)).toBeNull();
    expect(logs.some((l) => l.includes("apple_token_exchange_failed"))).toBe(true);
    const all = logs.join("\n");
    expect(all).not.toContain(CODE);
    expect(all).not.toContain(REFRESH);
  });

  it("sends no exchange without an authorizationCode (older app builds)", async () => {
    const s = await signIn(appOn, "");
    expect(s.status).toBe(200);
    expect(received).toHaveLength(0);
    expect(await stored(s.account.id)).toBeNull();
  });

  it("stores nothing without TOKEN_ENCRYPTION_KEY, and still signs in", async () => {
    const s = await signIn(appNoKey);
    expect(s.status).toBe(200);
    expect(received).toHaveLength(0);
    expect(await stored(s.account.id)).toBeNull();
    expect(logs.join("\n")).not.toContain(CODE);
  });

  it("deleting the account revokes the stored token with the right form fields, then deletes", async () => {
    const s = await signIn(appOn);
    received.length = 0;
    logs.length = 0;
    expect((await del(appOn, s.token)).status).toBe(204);
    expect(received).toHaveLength(1);
    const f = received[0];
    expect(f.path).toBe("/auth/revoke");
    expect(f.form.get("token")).toBe(REFRESH);
    expect(f.form.get("token_type_hint")).toBe("refresh_token");
    expect(f.form.get("client_id")).toBe(BUNDLE);
    expect(decodeJwt(f.form.get("client_secret")!).claims.sub).toBe(BUNDLE);
    expect(await stored(s.account.id)).toBeUndefined();
    expect(logs.some((l) => l.includes("apple_revoke_ok"))).toBe(true);
    expect(logs.join("\n")).not.toContain(REFRESH);
  });

  it("still deletes (204) when Apple refuses the revoke, and says so without secrets", async () => {
    const s = await signIn(appOn);
    received.length = 0;
    logs.length = 0;
    respond.set("/auth/revoke", { status: 500 });
    expect((await del(appOn, s.token)).status).toBe(204);
    expect(received[0].path).toBe("/auth/revoke");
    expect((await pool.query("SELECT 1 FROM accounts WHERE id = $1", [s.account.id])).rowCount).toBe(0);
    expect(logs.some((l) => l.includes("apple_revoke_failed"))).toBe(true);
    expect(logs.join("\n")).not.toContain(REFRESH);
  });

  it("skips revoke when no token is stored", async () => {
    const s = await signIn(appOn, "");
    expect((await del(appOn, s.token)).status).toBe(204);
    expect(received).toHaveLength(0);
  });
});
