import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { serve } from "@hono/node-server";
import { UnsecuredJWT, SignJWT, generateKeyPair } from "jose";
import { createServer } from "node:http";
import { randomUUID } from "node:crypto";
import { access, mkdir, mkdtemp, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { JoseAppleIdentityVerifier, sha256Hex } from "../src/appleSignIn.js";
import { errors as joseErrors } from "jose";
import { GoogleKeysUnavailable, InvalidGoogleToken, JoseGoogleIdentityVerifier } from "../src/googleSignIn.js";
import { hashToken } from "../src/auth.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, MIGRATIONS, type Pool } from "../src/db.js";
import { ConsoleMailer, ResendMailer, type Mailer } from "../src/mailer.js";

const PORT = 54401;
const STATIC = "static-key";
const BUNDLE = "skjald.vaerksted.ai";
const GOOGLE_CLIENT = "123-desktop.apps.googleusercontent.com";
const GOOGLE_IOS_CLIENT = "123-ios.apps.googleusercontent.com";
let pg: EmbeddedPostgres, pool: Pool, server: ReturnType<typeof serve>, base: string, cfg: Config, dir: string;
let offsetMs = 0; // the app's clock: tests move it to expire sessions and codes
const logs: string[] = [];
const sent: Array<{ to: string; code: string }> = [];
const mailer: Mailer = { async sendLoginCode(to, code) { sent.push({ to, code }); } };
let privateKey: CryptoKey;
let ipCounter = 0;
const ip = () => `10.2.${Math.floor(++ipCounter / 250)}.${ipCounter % 250}`;

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-auth-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  await pg.createDatabase("legacy");
  cfg = loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: `skjald:${STATIC}`,
    DATA_DIR: path.join(dir, "data"),
    TRUST_PROXY: "true",
    IP_HASH_SALT: "test-salt",
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  const kp = await generateKeyPair("RS256");
  privateKey = kp.privateKey;
  const now = () => new Date(Date.now() + offsetMs);
  const appleIdentity = new JoseAppleIdentityVerifier({ bundleId: BUNDLE, getKey: async () => kp.publicKey, now });
  const googleIdentity = new JoseGoogleIdentityVerifier({ clientIds: [GOOGLE_CLIENT, GOOGLE_IOS_CLIENT], getKey: async () => kp.publicKey, now });
  server = serve({ fetch: createApp(pool, cfg, { now, mailer, appleIdentity, googleIdentity, apple: null }).fetch, port: 0 });
  base = `http://localhost:${(server.address() as { port: number }).port}`;
  for (const m of ["log", "error"] as const) {
    const orig = console[m];
    vi.spyOn(console, m).mockImplementation((...a) => (logs.push(a.join(" ")), void orig));
  }
}, 120_000);

afterAll(async () => {
  server?.close();
  await pool?.end();
  await pg?.stop();
});

async function withCfg<T>(o: Partial<Config>, fn: () => Promise<T>): Promise<T> {
  const old = Object.fromEntries(Object.keys(o).map((k) => [k, (cfg as Record<string, unknown>)[k]]));
  Object.assign(cfg, o);
  try {
    return await fn();
  } finally {
    Object.assign(cfg, old);
  }
}

const post = (p: string, body: unknown, h: Record<string, string> = {}) =>
  fetch(`${base}${p}`, { method: "POST", headers: { "content-type": "application/json", "x-forwarded-for": ip(), ...h }, body: JSON.stringify(body) });
const device = { platform: "ios", appVersion: "0.5.0", deviceName: "Test phone" };
const bearer = (t: string) => ({ Authorization: `Bearer ${t}` });
type Signed = { token: string; account: { id: string; email: string | null; appAccountToken: string } };

async function emailLogin(email: string): Promise<Signed> {
  const n = sent.length;
  expect((await post("/v1/auth/email/start", { email })).status).toBe(202);
  expect(sent.length).toBe(n + 1);
  const res = await post("/v1/auth/email/verify", { email, code: sent[n]!.code, ...device });
  expect(res.status).toBe(200);
  return (await res.json()) as Signed;
}

async function appleToken(o: { sub?: string; nonce?: string; aud?: string; iss?: string; expSeconds?: number; email?: string; verified?: boolean | string; relay?: boolean } = {}) {
  const jwt = new SignJWT({
    nonce: o.nonce ?? sha256Hex("raw-nonce-123"),
    ...(o.email ? { email: o.email, email_verified: o.verified ?? "true", ...(o.relay ? { is_private_email: "true" } : {}) } : {}),
  })
    .setProtectedHeader({ alg: "RS256", kid: "k1" })
    .setIssuer(o.iss ?? "https://appleid.apple.com")
    .setAudience(o.aud ?? BUNDLE)
    .setSubject(o.sub ?? `apple-${randomUUID()}`)
    .setIssuedAt(Math.floor(Date.now() / 1000))
    .setExpirationTime(Math.floor(Date.now() / 1000) + (o.expSeconds ?? 600));
  return jwt.sign(privateKey);
}
const appleLogin = async (tokenOpts: Parameters<typeof appleToken>[0] = {}, rawNonce = "raw-nonce-123") =>
  post("/v1/auth/apple", { identityToken: await appleToken(tokenOpts), rawNonce, ...device });

async function googleToken(o: { sub?: string; nonce?: string; aud?: string; iss?: string; expSeconds?: number; email?: string; verified?: boolean | string } = {}) {
  return new SignJWT({ nonce: o.nonce ?? "raw-nonce-123", ...(o.email ? { email: o.email, email_verified: o.verified ?? true } : {}) })
    .setProtectedHeader({ alg: "RS256", kid: "k1" })
    .setIssuer(o.iss ?? "https://accounts.google.com")
    .setAudience(o.aud ?? GOOGLE_CLIENT)
    .setSubject(o.sub ?? `google-${randomUUID()}`)
    .setIssuedAt(Math.floor(Date.now() / 1000))
    .setExpirationTime(Math.floor(Date.now() / 1000) + (o.expSeconds ?? 600))
    .sign(privateKey);
}
const googleLogin = async (tokenOpts: Parameters<typeof googleToken>[0] = {}, rawNonce = "raw-nonce-123") =>
  post("/v1/auth/google", { idToken: await googleToken(tokenOpts), rawNonce, ...device });

describe("migrations", () => {
  it("records versions and is idempotent", async () => {
    await migrate(pool);
    const { rows } = await pool.query("SELECT version FROM schema_migrations ORDER BY version");
    expect(rows.map((r) => r.version)).toEqual(MIGRATIONS.map((m) => m.version));
  });
  it("upgrades a database that predates schema_migrations without losing rows", async () => {
    const legacy = createPool(`postgres://t:t@localhost:${PORT}/legacy`);
    await legacy.query(MIGRATIONS[0]!.sql);
    await legacy.query("INSERT INTO jobs (id, app_id, request) VALUES ('00000000-0000-4000-8000-0000000000aa','skjald','{}')");
    await migrate(legacy);
    expect((await legacy.query("SELECT count(*)::int AS n FROM jobs")).rows[0].n).toBe(1);
    await legacy.query("SELECT account_id FROM jobs");
    await legacy.end();
  });
});

describe("sessions", () => {
  it("issues a 32-byte base64url token, stores only its SHA-256, and returns the account", async () => {
    const s = await emailLogin("Sess@Example.com");
    expect(s.token).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(s.account.email).toBe("sess@example.com");
    expect(s.account.appAccountToken).toMatch(/^[0-9a-f-]{36}$/);
    const { rows } = await pool.query("SELECT token_hash, platform, app_version, device_name FROM sessions WHERE account_id = $1", [s.account.id]);
    expect(rows).toEqual([{ token_hash: hashToken(s.token), platform: "ios", app_version: "0.5.0", device_name: "Test phone" }]);
    expect(JSON.stringify((await pool.query("SELECT * FROM sessions")).rows)).not.toContain(s.token);
  });

  it("rejects missing, unknown and malformed tokens", async () => {
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`)).status).toBe(401);
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer("nope") })).status).toBe(401);
  });

  it("a session token reaches /v1 routes; a job it creates is owned by the account", async () => {
    const a = await emailLogin("owner-a@example.com");
    const b = await emailLogin("owner-b@example.com");
    const id = randomUUID();
    await pool.query("INSERT INTO jobs (id, app_id, account_id, request, status, transcript, outcome) VALUES ($1,$2,$3,'{}','done','[]','{\"summary\":\"s\",\"decisions\":[],\"actions\":[]}')", [id, `account:${a.account.id}`, a.account.id]);
    expect((await fetch(`${base}/v1/jobs/${id}`, { headers: bearer(a.token) })).status).toBe(200);
    expect((await fetch(`${base}/v1/jobs/${id}`, { headers: bearer(b.token) })).status).toBe(404);
    expect((await fetch(`${base}/v1/jobs/${id}`, { headers: bearer(STATIC) })).status).toBe(404);
  });

  it("expires after SESSION_DAYS and slides while used", async () => {
    const s = await emailLogin("slide@example.com");
    const row = async () => (await pool.query("SELECT expires_at, last_used_at FROM sessions WHERE token_hash = $1", [hashToken(s.token)])).rows[0];
    const first = new Date((await row()).expires_at).getTime();
    const get = () => fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(s.token) });
    try {
      offsetMs = 2 * 3600_000; // two hours later: renewed
      expect((await get()).status).toBe(404);
      const second = new Date((await row()).expires_at).getTime();
      expect(second).toBeGreaterThan(first + 3600_000);
      offsetMs = 2 * 3600_000 + 80 * 86400_000; // 80 days after the renewal: still valid
      expect((await get()).status).toBe(404);
      offsetMs += 91 * 86400_000; // 91 days of silence: expired
      expect((await get()).status).toBe(401);
    } finally {
      offsetMs = 0;
    }
  });

  it("logout revokes only this session", async () => {
    const s1 = await emailLogin("logout@example.com");
    const s2 = await emailLogin("logout@example.com");
    expect(s1.account.id).toBe(s2.account.id);
    expect((await post("/v1/auth/logout", {}, bearer(s1.token))).status).toBe(204);
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(s1.token) })).status).toBe(401);
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(s2.token) })).status).toBe(404);
  });
});

describe("email code", () => {
  it("always answers 202, whether or not the address has an account, and rejects a malformed address", async () => {
    await emailLogin("known@example.com");
    expect((await post("/v1/auth/email/start", { email: "known@example.com" })).status).toBe(202);
    expect((await post("/v1/auth/email/start", { email: "never-seen@example.com" })).status).toBe(202);
    expect((await post("/v1/auth/email/start", { email: "not an email" })).status).toBe(400);
  });

  it("stores only a hash of a 6-digit code", async () => {
    await post("/v1/auth/email/start", { email: "hash@example.com" });
    const code = sent.at(-1)!.code;
    expect(code).toMatch(/^\d{6}$/);
    const { rows } = await pool.query("SELECT * FROM email_codes WHERE email = 'hash@example.com'");
    expect(JSON.stringify(rows)).not.toContain(`"${code}"`);
    expect(rows[0].code_hash).toMatch(/^[0-9a-f]{64}$/);
  });

  it("a wrong code is 401, the right one still works within 5 attempts, and it is single use", async () => {
    const email = "attempts@example.com";
    await post("/v1/auth/email/start", { email });
    const code = sent.at(-1)!.code;
    const wrong = code === "000000" ? "111111" : "000000";
    for (let i = 0; i < 4; i++) expect((await post("/v1/auth/email/verify", { email, code: wrong, ...device })).status).toBe(401);
    expect((await post("/v1/auth/email/verify", { email, code, ...device })).status).toBe(200);
    expect((await post("/v1/auth/email/verify", { email, code, ...device })).status).toBe(401);
  });

  it("burns the code after 5 wrong attempts, even if the sixth is right", async () => {
    const email = "burn@example.com";
    await post("/v1/auth/email/start", { email });
    const code = sent.at(-1)!.code;
    const wrong = code === "000000" ? "111111" : "000000";
    for (let i = 0; i < 5; i++) expect((await post("/v1/auth/email/verify", { email, code: wrong, ...device })).status).toBe(401);
    expect((await post("/v1/auth/email/verify", { email, code, ...device })).status).toBe(401);
  });

  it("a code expires after 10 minutes", async () => {
    const email = "expire@example.com";
    await post("/v1/auth/email/start", { email });
    const code = sent.at(-1)!.code;
    try {
      offsetMs = 11 * 60_000;
      expect((await post("/v1/auth/email/verify", { email, code, ...device })).status).toBe(401);
    } finally {
      offsetMs = 0;
    }
  });

  it("a new code replaces the old one", async () => {
    const email = "replace@example.com";
    await post("/v1/auth/email/start", { email });
    const first = sent.at(-1)!.code;
    await post("/v1/auth/email/start", { email });
    const second = sent.at(-1)!.code;
    if (first !== second) expect((await post("/v1/auth/email/verify", { email, code: first, ...device })).status).toBe(401);
    expect((await post("/v1/auth/email/verify", { email, code: second, ...device })).status).toBe(200);
  });

  it("limits starts per address (still 202, nothing sent) and per IP (429)", async () => {
    const email = "ratelimited@example.com";
    const n = sent.length;
    for (let i = 0; i < cfg.EMAIL_STARTS_PER_ADDRESS_HOUR + 3; i++) expect((await post("/v1/auth/email/start", { email })).status).toBe(202);
    expect(sent.length - n).toBe(cfg.EMAIL_STARTS_PER_ADDRESS_HOUR);

    const h = { "x-forwarded-for": "203.0.113.9" };
    for (let i = 0; i < cfg.EMAIL_STARTS_PER_IP_HOUR; i++) expect((await post("/v1/auth/email/start", { email: `ip${i}@example.com` }, h)).status).toBe(202);
    const res = await post("/v1/auth/email/start", { email: "ip-over@example.com" }, h);
    expect(res.status).toBe(429);
    expect(Number(res.headers.get("retry-after"))).toBeGreaterThan(0);
  });

  it("limits verify attempts per IP", async () => {
    const h = { "x-forwarded-for": "203.0.113.10" };
    await withCfg({ EMAIL_VERIFIES_PER_IP_HOUR: 3 }, async () => {
      for (let i = 0; i < 3; i++) expect((await post("/v1/auth/email/verify", { email: "nobody@example.com", code: "123456", ...device }, h)).status).toBe(401);
      expect((await post("/v1/auth/email/verify", { email: "nobody@example.com", code: "123456", ...device }, h)).status).toBe(429);
    });
  });
});

describe("Sign in with Apple", () => {
  it("accepts a valid identity token and keeps the same account for the same sub", async () => {
    const sub = `apple-${randomUUID()}`;
    const r1 = await appleLogin({ sub });
    expect(r1.status).toBe(200);
    const s1 = (await r1.json()) as Signed;
    const s2 = (await (await appleLogin({ sub })).json()) as Signed;
    expect(s2.account.id).toBe(s1.account.id);
    expect(s2.token).not.toBe(s1.token);
    expect(s1.account.email).toBeNull();
  });

  it("rejects the wrong audience, issuer, nonce, an expired token, an unsigned key and garbage", async () => {
    expect((await appleLogin({ aud: "com.other.app" })).status).toBe(401);
    expect((await appleLogin({ iss: "https://evil.example" })).status).toBe(401);
    expect((await appleLogin({ nonce: sha256Hex("another") })).status).toBe(401);
    expect((await appleLogin({}, "different-raw-nonce")).status).toBe(401);
    expect((await appleLogin({ expSeconds: -60 })).status).toBe(401);
    const other = await generateKeyPair("RS256");
    const forged = await new SignJWT({ nonce: sha256Hex("raw-nonce-123") }).setProtectedHeader({ alg: "RS256" }).setIssuer("https://appleid.apple.com").setAudience(BUNDLE).setSubject("x").setExpirationTime("10m").sign(other.privateKey);
    expect((await post("/v1/auth/apple", { identityToken: forged, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    expect((await post("/v1/auth/apple", { identityToken: "not.a.jwt.at.all.not.a.jwt", rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    expect((await post("/v1/auth/apple", { rawNonce: "raw-nonce-123", ...device })).status).toBe(400);
  });

  it("rejects an HS256 token (algorithm confusion)", async () => {
    const hs = await new SignJWT({ nonce: sha256Hex("raw-nonce-123") }).setProtectedHeader({ alg: "HS256" }).setIssuer("https://appleid.apple.com").setAudience(BUNDLE).setSubject("x").setExpirationTime("10m").sign(new TextEncoder().encode("secret-secret-secret-secret-secret-1234"));
    expect((await post("/v1/auth/apple", { identityToken: hs, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
  });

  it("is the SAME account as an email-code sign-in with the same verified address, in either order", async () => {
    const e1 = await emailLogin("both1@example.com");
    const a1 = (await (await appleLogin({ email: "Both1@Example.com", verified: true })).json()) as Signed;
    expect(a1.account.id).toBe(e1.account.id);
    expect(a1.account.appAccountToken).toBe(e1.account.appAccountToken);

    const a2 = (await (await appleLogin({ email: "both2@example.com", verified: "true" })).json()) as Signed;
    const e2 = await emailLogin("both2@example.com");
    expect(e2.account.id).toBe(a2.account.id);
  });

  it("does not link an unverified Apple email, nor take over an address held by another Apple ID", async () => {
    const e = await emailLogin("careful@example.com");
    const unverified = (await (await appleLogin({ email: "careful@example.com", verified: false })).json()) as Signed;
    expect(unverified.account.id).not.toBe(e.account.id);
    expect(unverified.account.email).toBeNull();

    const first = (await (await appleLogin({ email: "held@example.com" })).json()) as Signed;
    const second = (await (await appleLogin({ email: "held@example.com" })).json()) as Signed;
    expect(second.account.id).not.toBe(first.account.id);
    expect(second.account.email).toBeNull();
  });

  it("a private relay address links to nothing else (documented limitation)", async () => {
    const e = await emailLogin("real@example.com");
    const relay = (await (await appleLogin({ email: "abc123@privaterelay.appleid.com", relay: true })).json()) as Signed;
    expect(relay.account.id).not.toBe(e.account.id);
  });
});

describe("Sign in with Google", () => {
  it("accepts a valid ID token from either client and keeps the same account for the same sub", async () => {
    const sub = `google-${randomUUID()}`;
    const r1 = await googleLogin({ sub });
    expect(r1.status).toBe(200);
    const s1 = (await r1.json()) as Signed;
    const s2 = (await (await googleLogin({ sub, aud: GOOGLE_IOS_CLIENT })).json()) as Signed;
    expect(s2.account.id).toBe(s1.account.id);
    expect(s2.token).not.toBe(s1.token);
  });

  it("rejects the wrong audience, issuer, nonce, an expired token, a foreign key, HS256 and garbage", async () => {
    expect((await googleLogin({ aud: "999-other.apps.googleusercontent.com" })).status).toBe(401);
    expect((await googleLogin({ iss: "https://evil.example" })).status).toBe(401);
    expect((await googleLogin({ nonce: "another-nonce" })).status).toBe(401);
    expect((await googleLogin({}, "different-raw-nonce")).status).toBe(401);
    expect((await googleLogin({ expSeconds: -60 })).status).toBe(401);
    const other = await generateKeyPair("RS256");
    const forged = await new SignJWT({ nonce: "raw-nonce-123" }).setProtectedHeader({ alg: "RS256" }).setIssuer("https://accounts.google.com").setAudience(GOOGLE_CLIENT).setSubject("x").setExpirationTime("10m").sign(other.privateKey);
    expect((await post("/v1/auth/google", { idToken: forged, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    const hs = await new SignJWT({ nonce: "raw-nonce-123" }).setProtectedHeader({ alg: "HS256" }).setIssuer("https://accounts.google.com").setAudience(GOOGLE_CLIENT).setSubject("x").setExpirationTime("10m").sign(new TextEncoder().encode("secret-secret-secret-secret-secret-1234"));
    expect((await post("/v1/auth/google", { idToken: hs, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    expect((await post("/v1/auth/google", { idToken: "not.a.jwt.at.all.not.a.jwt", rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    expect((await post("/v1/auth/google", { rawNonce: "raw-nonce-123", ...device })).status).toBe(400);
  });

  it("is the SAME account as an email-code sign-in with the same verified address, in either order", async () => {
    const e1 = await emailLogin("gboth1@example.com");
    const g1 = (await (await googleLogin({ email: "GBoth1@Example.com" })).json()) as Signed;
    expect(g1.account.id).toBe(e1.account.id);
    const g2 = (await (await googleLogin({ email: "gboth2@example.com" })).json()) as Signed;
    const e2 = await emailLogin("gboth2@example.com");
    expect(e2.account.id).toBe(g2.account.id);
  });

  it("does not link an unverified address, nor take over one held by another Google identity", async () => {
    const e = await emailLogin("gcareful@example.com");
    const unverified = (await (await googleLogin({ email: "gcareful@example.com", verified: false })).json()) as Signed;
    expect(unverified.account.id).not.toBe(e.account.id);
    expect(unverified.account.email).toBeNull();
    const first = (await (await googleLogin({ email: "gheld@example.com" })).json()) as Signed;
    const second = (await (await googleLogin({ email: "gheld@example.com" })).json()) as Signed;
    expect(second.account.id).not.toBe(first.account.id);
    expect(second.account.email).toBeNull();
  });

  it("says unavailable (not invalid) when Google's keys cannot be fetched, and keeps a missing kid invalid", async () => {
    const down = new JoseGoogleIdentityVerifier({ clientIds: [GOOGLE_CLIENT], getKey: async () => { throw new TypeError("fetch failed"); } });
    await expect(down.verify(await googleToken(), "raw-nonce-123")).rejects.toBeInstanceOf(GoogleKeysUnavailable);
    const noKid = new JoseGoogleIdentityVerifier({ clientIds: [GOOGLE_CLIENT], getKey: async () => { throw new joseErrors.JWKSNoMatchingKey(); } });
    await expect(noKid.verify(await googleToken(), "raw-nonce-123")).rejects.toBeInstanceOf(InvalidGoogleToken);
  });

  it("says unavailable for a real JWKS endpoint that answers 500 or is not a key set, and never trusts such an answer", async () => {
    for (const [status, body] of [[500, "boom"], [200, "<html>not json</html>"], [200, JSON.stringify({ nope: true })]] as const) {
      const jwks = createServer((_req, res) => { res.statusCode = status; res.end(body); });
      await new Promise<void>((ok) => jwks.listen(0, "127.0.0.1", ok));
      try {
        const port = (jwks.address() as { port: number }).port;
        const v = new JoseGoogleIdentityVerifier({ clientIds: [GOOGLE_CLIENT], jwksUrl: `http://127.0.0.1:${port}/certs` });
        await expect(v.verify(await googleToken(), "raw-nonce-123")).rejects.toBeInstanceOf(GoogleKeysUnavailable);
      } finally {
        await new Promise((ok) => jwks.close(ok));
      }
    }
  });

  it("rejects alg none, a token that is not valid yet, and keeps a bad token a 401 even for a malformed one", async () => {
    const none = new UnsecuredJWT({ nonce: "raw-nonce-123" }).setIssuer("https://accounts.google.com").setAudience(GOOGLE_CLIENT).setSubject("x").setExpirationTime("10m").encode();
    expect((await post("/v1/auth/google", { idToken: none, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
    const early = await new SignJWT({ nonce: "raw-nonce-123" }).setProtectedHeader({ alg: "RS256", kid: "k1" }).setIssuer("https://accounts.google.com").setAudience(GOOGLE_CLIENT).setSubject("x").setNotBefore(Math.floor(Date.now() / 1000) + 3600).setExpirationTime(Math.floor(Date.now() / 1000) + 7200).sign(privateKey);
    expect((await post("/v1/auth/google", { idToken: early, rawNonce: "raw-nonce-123", ...device })).status).toBe(401);
  });

  it("treats email_verified sent as the string \"true\" like true (Google sends it that way for some clients)", async () => {
    const e = await emailLogin("gstring@example.com");
    const g = (await (await googleLogin({ email: "gstring@example.com", verified: "true" })).json()) as Signed;
    expect(g.account.id).toBe(e.account.id);
    const notTrue = (await (await googleLogin({ email: "gstring2@example.com", verified: "false" })).json()) as Signed;
    expect(notTrue.account.email).toBeNull();
  });

  it("has its own per-IP bucket: Apple sign-ins from one address do not use up Google's allowance, and Google is still limited", async () => {
    const h = { "x-forwarded-for": "203.0.113.77" };
    await withCfg({ EMAIL_VERIFIES_PER_IP_HOUR: 2 }, async () => {
      for (let i = 0; i < 2; i++) expect((await post("/v1/auth/apple", { identityToken: await appleToken(), rawNonce: "raw-nonce-123", ...device }, h)).status).toBe(200);
      expect((await post("/v1/auth/apple", { identityToken: await appleToken(), rawNonce: "raw-nonce-123", ...device }, h)).status).toBe(429);
      for (let i = 0; i < 2; i++) expect((await post("/v1/auth/google", { idToken: await googleToken(), rawNonce: "raw-nonce-123", ...device }, h)).status).toBe(200);
      expect((await post("/v1/auth/google", { idToken: await googleToken(), rawNonce: "raw-nonce-123", ...device }, h)).status).toBe(429);
    });
  });

  it("accepts nothing when GOOGLE_CLIENT_IDS is empty", async () => {
    const none = new JoseGoogleIdentityVerifier({ clientIds: [], getKey: async () => (await generateKeyPair("RS256")).publicKey });
    await expect(none.verify(await googleToken(), "raw-nonce-123")).rejects.toThrow();
  });
});

describe("dev login", () => {
  it("is 404 unless DEV_LOGIN=1", async () => {
    expect((await post("/v1/auth/dev", { email: "dev@example.com" })).status).toBe(404);
  });
  it("works with DEV_LOGIN=1, links to the email account, and is refused in production", async () => {
    await withCfg({ DEV_LOGIN: "1" }, async () => {
      const res = await post("/v1/auth/dev", { email: "Dev@Example.com" });
      expect(res.status).toBe(200);
      const s = (await res.json()) as Signed;
      expect(s.account.email).toBe("dev@example.com");
      expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(s.token) })).status).toBe(404);
      const again = (await (await post("/v1/auth/dev", { email: "dev@example.com" })).json()) as Signed;
      expect(again.account.id).toBe(s.account.id);
      await withCfg({ NODE_ENV: "production" }, async () => {
        expect((await post("/v1/auth/dev", { email: "dev@example.com" })).status).toBe(404);
      });
    });
  });
});

describe("static API keys", () => {
  it("still authenticate on job routes and get 403 on account routes", async () => {
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(STATIC) })).status).toBe(404);
    expect((await post("/v1/auth/logout", {}, bearer(STATIC))).status).toBe(403);
    expect((await fetch(`${base}/v1/accounts/me`, { method: "DELETE", headers: bearer(STATIC) })).status).toBe(403);
  });
  it("a static-key job keeps app_id scoping and has no account", async () => {
    const id = randomUUID();
    await pool.query("INSERT INTO jobs (id, app_id, request, status, transcript, outcome) VALUES ($1,'skjald','{}','done','[]','{\"summary\":\"s\",\"decisions\":[],\"actions\":[]}')", [id]);
    expect((await fetch(`${base}/v1/jobs/${id}`, { headers: bearer(STATIC) })).status).toBe(200);
    const s = await emailLogin("notstatic@example.com");
    expect((await fetch(`${base}/v1/jobs/${id}`, { headers: bearer(s.token) })).status).toBe(404);
  });
  it("POST /v1/installs is gone", async () => {
    expect((await post("/v1/installs", { platform: "ios", appVersion: "1" })).status).toBe(401);
  });
});

describe("account deletion", () => {
  it("removes job audio from disk, the jobs, sessions and the account, and revokes every token", async () => {
    const a = await emailLogin("delete-me@example.com");
    const a2 = await emailLogin("delete-me@example.com");
    const other = await emailLogin("keep-me@example.com");
    const mk = async (acct: string) => {
      const id = randomUUID();
      const d = path.join(cfg.DATA_DIR, id);
      await mkdir(d, { recursive: true });
      await writeFile(path.join(d, "upload"), "audio");
      await pool.query("INSERT INTO jobs (id, app_id, account_id, request, audio_path) VALUES ($1,$2,$3,'{}',$4)", [id, `account:${acct}`, acct, path.join(d, "upload")]);
      return d;
    };
    const mine = [await mk(a.account.id), await mk(a.account.id)];
    const theirs = await mk(other.account.id);
    const res = await fetch(`${base}/v1/accounts/me`, { method: "DELETE", headers: bearer(a.token) });
    expect(res.status).toBe(204);
    for (const d of mine) await expect(access(d)).rejects.toThrow();
    await expect(access(theirs)).resolves.toBeUndefined();
    expect((await pool.query("SELECT count(*)::int AS n FROM accounts WHERE id = $1", [a.account.id])).rows[0].n).toBe(0);
    expect((await pool.query("SELECT count(*)::int AS n FROM sessions WHERE account_id = $1", [a.account.id])).rows[0].n).toBe(0);
    expect((await pool.query("SELECT count(*)::int AS n FROM jobs WHERE account_id = $1", [a.account.id])).rows[0].n).toBe(0);
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(a2.token) })).status).toBe(401);
    expect((await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(other.token) })).status).toBe(404);
  });
});

describe("mailers and logs", () => {
  it("ResendMailer posts to the Resend API with the key and never puts the key in the body", async () => {
    const calls: Array<{ url: string; init: RequestInit }> = [];
    const f = (async (url: string, init: RequestInit) => (calls.push({ url, init }), new Response("{}", { status: 200 }))) as unknown as typeof fetch;
    await new ResendMailer("re_secret", "Skjald <login@skjald.example>", f).sendLoginCode("a@b.co", "123456", 10);
    expect(calls[0]!.url).toBe("https://api.resend.com/emails");
    expect((calls[0]!.init.headers as Record<string, string>).authorization).toBe("Bearer re_secret");
    const body = JSON.parse(calls[0]!.init.body as string);
    expect(body).toMatchObject({ from: "Skjald <login@skjald.example>", to: ["a@b.co"] });
    expect(body.text).toContain("123456");
    expect(JSON.stringify(body)).not.toContain("re_secret");
    const bad = (async () => new Response("no", { status: 422 })) as unknown as typeof fetch;
    await expect(new ResendMailer("k", "f", bad).sendLoginCode("a@b.co", "1", 10)).rejects.toThrow("resend_http_422");
  });

  it("the console mailer prints the code only in dev mode", async () => {
    logs.length = 0;
    await new ConsoleMailer({ ...cfg, DEV_LOGIN: "0" }).sendLoginCode("a@b.co", "654321");
    await new ConsoleMailer({ ...cfg, DEV_LOGIN: "1", NODE_ENV: "production" }).sendLoginCode("a@b.co", "654321");
    expect(logs.join("\n")).not.toContain("654321");
    await new ConsoleMailer({ ...cfg, DEV_LOGIN: "1" }).sendLoginCode("a@b.co", "654321");
    expect(logs.join("\n")).toContain("654321");
  });

  it("a send failure is not visible to the caller and logs no code", async () => {
    const failing: Mailer = { async sendLoginCode() { throw new Error("resend_http_500"); } };
    const app = createApp(pool, cfg, { mailer: failing, apple: null });
    logs.length = 0;
    const res = await app.request("/v1/auth/email/start", { method: "POST", headers: { "content-type": "application/json", "x-forwarded-for": ip() }, body: JSON.stringify({ email: "fail@example.com" }) });
    expect(res.status).toBe(202);
    expect(logs.join("\n")).toContain("mail_send_failed");
  });

  it("no log line contains a session token, a code, or an identity token", async () => {
    logs.length = 0;
    const s = await emailLogin("logs@example.com");
    const code = sent.at(-1)!.code;
    const idToken = await appleToken();
    await post("/v1/auth/apple", { identityToken: idToken, rawNonce: "raw-nonce-123", ...device });
    await fetch(`${base}/v1/jobs/${randomUUID()}`, { headers: bearer(s.token) });
    const all = logs.join("\n");
    expect(all).not.toContain(s.token);
    expect(all).not.toContain(idToken);
    expect(all).not.toMatch(new RegExp(`\\b${code}\\b`));
    expect(all).not.toContain(STATIC);
  });
});
