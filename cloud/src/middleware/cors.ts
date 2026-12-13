import type { MiddlewareHandler } from "hono";
import { cors } from "hono/cors";
import type { Config } from "../config.js";

/**
 * "https://app.example.com, http://localhost:5173" -> the list of origins. Exact origins only: a "*", a path or
 * anything that is not scheme://host[:port] stops the service at startup, so the API cannot be opened to every site by a typo.
 */
export function parseOrigins(raw: string): string[] {
  const out: string[] = [];
  for (const part of raw.split(",")) {
    const o = part.trim();
    if (!o) continue;
    let u: URL;
    try {
      u = new URL(o);
    } catch {
      throw new Error(`CORS_ALLOWED_ORIGINS: "${o}" is not an origin`);
    }
    if ((u.protocol !== "https:" && u.protocol !== "http:") || u.origin !== o) throw new Error(`CORS_ALLOWED_ORIGINS: "${o}" must be exactly scheme://host[:port]`);
    out.push(u.origin);
  }
  return out;
}

/**
 * Lets a browser client on a listed origin call the API (the web app). Unset CORS_ALLOWED_ORIGINS: no CORS headers at all,
 * the service answers as before. Auth is a bearer token, never a cookie, so no credentials are allowed.
 * Mount it first: a preflight (OPTIONS) is answered here, before auth and the client version gate.
 */
export function corsMiddleware(cfg: Pick<Config, "CORS_ALLOWED_ORIGINS">): MiddlewareHandler {
  const allowed = new Set(parseOrigins(cfg.CORS_ALLOWED_ORIGINS));
  if (allowed.size === 0) return (_c, next) => next();
  return cors({
    origin: (origin) => (allowed.has(origin) ? origin : null),
    allowMethods: ["GET", "POST", "PUT", "DELETE", "OPTIONS"],
    allowHeaders: ["Authorization", "Content-Type", "X-Skjald-Client"],
    exposeHeaders: ["X-Request-Id", "X-Skjald-Api", "Retry-After"],
    maxAge: 600,
  });
}
