import { createHash, randomBytes } from "node:crypto";
import type { Context, MiddlewareHandler } from "hono";
import type { Config } from "./config.js";
import { parseApiKeys } from "./config.js";
import type { Pool } from "./db.js";

export const hashToken = (token: string) => createHash("sha256").update(token).digest("hex");
/** 32 random bytes, base64url. */
export const newToken = () => randomBytes(32).toString("base64url");
export const hashIp = (ip: string, salt: string) => createHash("sha256").update(`${salt}|${ip}`).digest("hex");

export async function createInstall(pool: Pool, platform: string, appVersion: string): Promise<{ installId: string; token: string }> {
  const token = newToken();
  const { rows } = await pool.query("INSERT INTO installs (token_hash, platform, app_version) VALUES ($1,$2,$3) RETURNING id", [hashToken(token), platform, appVersion]);
  return { installId: rows[0].id, token };
}

export type AuthVars = { appId: string; installId: string | null; requestId: string };

/**
 * Dual-token auth. The token is looked up by its SHA-256 (an indexed equality on a hash, so there is no
 * byte-by-byte comparison of a secret to time). Install jobs are owned as app_id "install:<uuid>"; a static key
 * keeps its configured app id and has no install (no plan, quota or per-install rate limit).
 */
export function authMiddleware(pool: Pool, cfg: Config): MiddlewareHandler<{ Variables: AuthVars }> {
  const keys = parseApiKeys(cfg.API_KEYS);
  const keyByHash = new Map([...keys].map(([key, app]) => [hashToken(key), app]));
  return async (c, next) => {
    if (c.req.method === "POST" && c.req.path === "/v1/installs") return next();
    const token = c.req.header("authorization")?.replace(/^Bearer\s+/i, "").trim();
    if (!token) return c.json({ error: "Unauthorized" }, 401);
    const h = hashToken(token);
    const staticApp = keyByHash.get(h);
    if (staticApp) {
      c.set("appId", staticApp);
      c.set("installId", null);
      return next();
    }
    const { rows } = await pool.query("UPDATE installs SET last_seen_at = now() WHERE token_hash = $1 RETURNING id", [h]);
    if (!rows[0]) return c.json({ error: "Unauthorized" }, 401);
    c.set("appId", `install:${rows[0].id}`);
    c.set("installId", rows[0].id);
    return next();
  };
}

/** Client IP for the per-IP install limit. Behind a proxy set TRUST_PROXY=true and make the proxy overwrite X-Forwarded-For. */
export function clientIp(c: Context, cfg: Config): string {
  if (cfg.TRUST_PROXY === "true") {
    const xff = c.req.header("x-forwarded-for")?.split(",")[0]?.trim();
    if (xff) return xff;
  }
  return (c.env as { incoming?: { socket?: { remoteAddress?: string } } })?.incoming?.socket?.remoteAddress ?? "unknown";
}
