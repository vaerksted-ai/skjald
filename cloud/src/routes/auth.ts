import { randomInt } from "node:crypto";
import { z } from "zod";
import { accountForApple, accountForEmail, accountForGoogle, setAppleRefreshToken, codeHash, createSession, hashesEqual, normalizeEmail, type Account } from "../accounts.js";
import { InvalidIdentityToken, JoseAppleIdentityVerifier } from "../appleSignIn.js";
import { GoogleKeysUnavailable, InvalidGoogleToken, JoseGoogleIdentityVerifier, parseClientIds } from "../googleSignIn.js";
import { buildAppleRevocation, encryptToken } from "../appleRevoke.js";
import { clientIp, hashIp } from "../auth.js";
import type { App, Ctx } from "../context.js";
import { log } from "../log.js";
import { defaultMailer, devAllows, isDevMode } from "../mailer.js";
import { hit, pruneRate } from "../ratelimit.js";

const Platform = z.enum(["ios", "ipados", "macos", "watchos", "windows", "linux"]);
const Device = { platform: Platform, appVersion: z.string().min(1).max(40), deviceName: z.string().max(80).optional() };
const Email = z.string().trim().max(254).email();
const AppleBody = z.object({ identityToken: z.string().min(20).max(20000), rawNonce: z.string().min(8).max(200), authorizationCode: z.string().min(1).max(4000).optional(), ...Device });
const GoogleBody = z.object({ idToken: z.string().min(20).max(20000), rawNonce: z.string().min(8).max(200), ...Device });
const StartBody = z.object({ email: Email });
const VerifyBody = z.object({ email: Email, code: z.string().regex(/^\d{6}$/), ...Device });
const DevBody = z.object({ email: Email, platform: z.string().max(20).default("dev"), appVersion: z.string().max(40).default("dev"), deviceName: z.string().max(80).optional() });

const view = (a: Account) => ({ id: a.id, email: a.email, appAccountToken: a.appAccountToken });

/** /v1/auth/apple, /email/start, /email/verify, /dev. Public: registered before the auth middleware. */
export function registerAuthRoutes(app: App, ctx: Ctx): void {
  const { pool, cfg, now } = ctx;
  const mailer = ctx.mailer ?? defaultMailer(cfg);
  const apple = ctx.appleIdentity ?? new JoseAppleIdentityVerifier({ bundleId: cfg.APPLE_BUNDLE_ID, now });
  const google = ctx.googleIdentity ?? new JoseGoogleIdentityVerifier({ clientIds: parseClientIds(cfg.GOOGLE_CLIENT_IDS), now });
  const revocation = buildAppleRevocation(cfg, ctx.appleTokens);
  if (cfg.DEV_LOGIN === "1" && cfg.NODE_ENV === "production") log("warn", "dev_login_ignored_in_production", {});
  if (isDevMode(cfg) && cfg.NODE_ENV !== "development" && !cfg.DEV_LOGIN_EMAILS.trim()) log("warn", "dev_login_needs_allowlist", { nodeEnv: cfg.NODE_ENV });
  const ipKey = (c: Parameters<typeof clientIp>[0]) => hashIp(clientIp(c, cfg), cfg.IP_HASH_SALT);
  const tooMany = (c: { header: (k: string, v: string) => void; json: (b: unknown, s: 429) => Response }, retryAfter: number) => {
    c.header("Retry-After", String(retryAfter));
    return c.json({ error: "Too many attempts. Try again later." }, 429);
  };

  app.post("/v1/auth/apple", async (c) => {
    const body = AppleBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {identityToken, rawNonce, platform, appVersion}" }, 400);
    const ip = await hit(pool, `authip:${ipKey(c)}`, cfg.EMAIL_VERIFIES_PER_IP_HOUR, 3600, now());
    if (!ip.ok) return tooMany(c, ip.retryAfter);
    let identity;
    try {
      identity = await apple.verify(body.data.identityToken, body.data.rawNonce);
    } catch (e) {
      if (!(e instanceof InvalidIdentityToken)) log("error", "apple_identity_error", { rid: c.get("requestId") });
      return c.json({ error: "Apple sign-in could not be verified" }, 401);
    }
    const account = await accountForApple(pool, identity, now());
    // Apple's code is single use and lives about five minutes: swap it for a refresh token now, so deleting the account can revoke the grant.
    // Best effort: whatever goes wrong here, the person is still signed in.
    if (body.data.authorizationCode && revocation.client && revocation.key) {
      try {
        const refresh = await revocation.client.exchangeCode(body.data.authorizationCode);
        await setAppleRefreshToken(pool, account.id, encryptToken(revocation.key, refresh));
      } catch {
        log("warn", "apple_token_exchange_failed", { rid: c.get("requestId") });
      }
    }
    const token = await createSession(pool, cfg, account.id, body.data, now());
    return c.json({ token, account: view(account) }, 200);
  });

  app.post("/v1/auth/google", async (c) => {
    const body = GoogleBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {idToken, rawNonce, platform, appVersion}" }, 400);
    const ip = await hit(pool, `googleip:${ipKey(c)}`, cfg.EMAIL_VERIFIES_PER_IP_HOUR, 3600, now());
    if (!ip.ok) return tooMany(c, ip.retryAfter);
    let identity;
    try {
      identity = await google.verify(body.data.idToken, body.data.rawNonce);
    } catch (e) {
      if (e instanceof GoogleKeysUnavailable) {
        log("warn", "google_keys_unavailable", { rid: c.get("requestId") });
        return c.json({ error: "Google sign-in is unavailable right now. Try again in a moment." }, 503);
      }
      if (!(e instanceof InvalidGoogleToken)) log("error", "google_identity_error", { rid: c.get("requestId") });
      return c.json({ error: "Google sign-in could not be verified" }, 401);
    }
    const account = await accountForGoogle(pool, identity, now());
    const token = await createSession(pool, cfg, account.id, body.data, now());
    return c.json({ token, account: view(account) }, 200);
  });

  app.post("/v1/auth/email/start", async (c) => {
    const body = StartBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {email}" }, 400);
    const email = normalizeEmail(body.data.email);
    const iph = ipKey(c);
    const ip = await hit(pool, `emailip:${iph}`, cfg.EMAIL_STARTS_PER_IP_HOUR, 3600, now());
    if (!ip.ok) return tooMany(c, ip.retryAfter);
    // Per address: past the limit the answer is still 202 and nothing is sent, so the response never tells.
    const addr = await hit(pool, `emailaddr:${codeHash(cfg, "addr", email)}`, cfg.EMAIL_STARTS_PER_ADDRESS_HOUR, 3600, now());
    if (addr.ok) {
      const code = String(randomInt(0, 1_000_000)).padStart(6, "0");
      const t = now();
      await pool.query(
        `INSERT INTO email_codes (email, code_hash, expires_at, attempts, created_ip_hash, created_at) VALUES ($1,$2,$3,0,$4,$5)
         ON CONFLICT (email) DO UPDATE SET code_hash = EXCLUDED.code_hash, expires_at = EXCLUDED.expires_at, attempts = 0, created_ip_hash = EXCLUDED.created_ip_hash, created_at = EXCLUDED.created_at`,
        [email, codeHash(cfg, email, code), new Date(t.getTime() + cfg.EMAIL_CODE_TTL_SECONDS * 1000), iph, t],
      );
      try {
        await mailer.sendLoginCode(email, code, Math.round(cfg.EMAIL_CODE_TTL_SECONDS / 60));
      } catch (e) {
        log("error", "mail_send_failed", { rid: c.get("requestId"), error: (e as Error).message });
      }
    }
    pruneRate(pool).catch(() => {});
    pool.query("DELETE FROM email_codes WHERE expires_at < $1", [new Date(now().getTime() - 3600_000)]).catch(() => {});
    return c.body(null, 202);
  });

  app.post("/v1/auth/email/verify", async (c) => {
    const body = VerifyBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {email, code, platform, appVersion}" }, 400);
    const email = normalizeEmail(body.data.email);
    const ip = await hit(pool, `verifyip:${ipKey(c)}`, cfg.EMAIL_VERIFIES_PER_IP_HOUR, 3600, now());
    if (!ip.ok) return tooMany(c, ip.retryAfter);
    // The attempt is counted before the comparison, atomically, so parallel guesses cannot exceed the limit.
    const { rows } = await pool.query<{ code_hash: string }>(
      "UPDATE email_codes SET attempts = attempts + 1 WHERE email = $1 AND expires_at > $2 AND attempts < $3 RETURNING code_hash",
      [email, now(), cfg.EMAIL_CODE_MAX_ATTEMPTS],
    );
    const wrong = () => c.json({ error: "That code is wrong or has expired" }, 401);
    if (!rows[0] || !hashesEqual(rows[0].code_hash, codeHash(cfg, email, body.data.code))) return wrong();
    const used = await pool.query("DELETE FROM email_codes WHERE email = $1 AND code_hash = $2", [email, rows[0].code_hash]);
    if (!used.rowCount) return wrong(); // a parallel request already used it
    const account = await accountForEmail(pool, email, now());
    const token = await createSession(pool, cfg, account.id, body.data, now());
    return c.json({ token, account: view(account) }, 200);
  });

  app.post("/v1/auth/dev", async (c) => {
    if (!isDevMode(cfg)) return c.json({ error: "Not found" }, 404);
    const body = DevBody.safeParse(await c.req.json().catch(() => null));
    if (!body.success) return c.json({ error: "Send {email}" }, 400);
    // Looks exactly like the route being off, so an unlisted address learns nothing.
    if (!devAllows(cfg, body.data.email)) return c.json({ error: "Not found" }, 404);
    const account = await accountForEmail(pool, body.data.email, now());
    const token = await createSession(pool, cfg, account.id, body.data, now());
    return c.json({ token, account: view(account) }, 200);
  });
}
