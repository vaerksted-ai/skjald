import { createHash, randomBytes } from "node:crypto";
import type { Context, MiddlewareHandler } from "hono";
import type { Config } from "./config.js";
import { parseApiKeys } from "./config.js";
import type { Env } from "./context.js";
import type { Pool } from "./db.js";

export const hashToken = (token: string) => createHash("sha256").update(token).digest("hex");
/** 32 random bytes, base64url. */
export const newToken = () => randomBytes(32).toString("base64url");
export const hashIp = (ip: string, salt: string) => createHash("sha256").update(`${salt}|${ip}`).digest("hex");

/** `installId` is always null since v3 (anonymous installs are gone); kept so older code paths still type-check. */
export type AuthVars = { appId: string; installId: string | null; requestId: string };

/** A session's expiry and last_used_at are renewed at most this often, so polling does not write on every request. */
const TOUCH_EVERY_MS = 60 * 60 * 1000;

/**
 * Bearer auth. The token is looked up by its SHA-256 (an indexed equality on a hash, so there is no byte-by-byte
 * comparison of a secret to time). A session token sets `accountId` and `appId = account:<id>` (job ownership);
 * a static API key keeps its configured app id and has no account (403 on account routes).
 * Sessions are sliding: using one renews it for SESSION_DAYS.
 */
export function authMiddleware(pool: Pool, cfg: Config, now: () => Date = () => new Date()): MiddlewareHandler<Env> {
  const keys = parseApiKeys(cfg.API_KEYS);
  const keyByHash = new Map([...keys].map(([key, app]) => [hashToken(key), app]));
  return async (c, next) => {
    const token = c.req.header("authorization")?.replace(/^Bearer\s+/i, "").trim();
    if (!token) return c.json({ error: "Unauthorized" }, 401);
    const h = hashToken(token);
    const staticApp = keyByHash.get(h);
    c.set("installId", null);
    if (staticApp) {
      c.set("appId", staticApp);
      return next();
    }
    const t = now();
    const { rows } = await pool.query<{ account_id: string; last_used_at: Date }>("SELECT account_id, last_used_at FROM sessions WHERE token_hash = $1 AND expires_at > $2", [h, t]);
    const s = rows[0];
    if (!s) return c.json({ error: "Unauthorized" }, 401);
    if (t.getTime() - new Date(s.last_used_at).getTime() > TOUCH_EVERY_MS) {
      const exp = new Date(t.getTime() + cfg.SESSION_DAYS * 86400_000);
      await pool.query("UPDATE sessions SET last_used_at = $2, expires_at = $3 WHERE token_hash = $1", [h, t, exp]);
      await pool.query("UPDATE accounts SET last_seen_at = $2 WHERE id = $1", [s.account_id, t]);
    }
    c.set("accountId", s.account_id);
    c.set("appId", `account:${s.account_id}`);
    return next();
  };
}

/** Client IP for per-IP limits. Behind a proxy set TRUST_PROXY=true and make the proxy overwrite X-Forwarded-For. */
export function clientIp(c: Context, cfg: Config): string {
  if (cfg.TRUST_PROXY === "true") {
    const xff = c.req.header("x-forwarded-for")?.split(",")[0]?.trim();
    if (xff) return xff;
  }
  return (c.env as { incoming?: { socket?: { remoteAddress?: string } } })?.incoming?.socket?.remoteAddress ?? "unknown";
}
