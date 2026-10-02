import type { MiddlewareHandler } from "hono";
import type { Config } from "../config.js";
import { log } from "../log.js";

/** The service's API version, sent on every response as X-Skjald-Api (contract v3). */
export const API_VERSION = "3";

/** Reachable by anything: probes and Apple's server-to-server callbacks carry no client header. */
const EXEMPT = new Set(["/health", "/ready", "/v1/apple/notifications"]);

/** "0.4.2" -> [0,4,2]. Non-numeric parts count as 0, a "-beta" suffix is ignored. null when there is no number at all. */
export function parseVersion(v: string): number[] | null {
  const m = /^v?(\d+(?:\.\d+)*)/.exec(v.trim());
  return m ? m[1]!.split(".").map(Number) : null;
}

/** Numeric semver comparison: -1, 0, 1. Missing parts are 0, so "1.2" equals "1.2.0" and "0.10.0" is above "0.9.0". */
export function compareVersions(a: number[], b: number[]): number {
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    const d = (a[i] ?? 0) - (b[i] ?? 0);
    if (d) return d < 0 ? -1 : 1;
  }
  return 0;
}

export function parseMinVersions(raw: string): Record<string, string> {
  let o: unknown;
  try {
    o = JSON.parse(raw || "{}");
  } catch {
    throw new Error('MIN_CLIENT_VERSIONS must be JSON like {"ios":"0.4.2","macos":"0.4.2"}');
  }
  if (!o || typeof o !== "object" || Array.isArray(o)) throw new Error("MIN_CLIENT_VERSIONS must be a JSON object");
  for (const [k, v] of Object.entries(o)) if (typeof v !== "string" || !parseVersion(v)) throw new Error(`MIN_CLIENT_VERSIONS.${k} is not a version`);
  return o as Record<string, string>;
}

/**
 * Reads `X-Skjald-Client: <platform>/<appVersion>`. A platform with a minimum and an older version gets 426 `upgrade_required`.
 * A missing header is accepted (old tools) unless REQUIRE_CLIENT_HEADER=1; an unparsable or unknown-platform one is accepted too:
 * the gate exists to retire known-bad releases, not to guess.
 */
export function clientVersionMiddleware(cfg: Pick<Config, "MIN_CLIENT_VERSIONS" | "REQUIRE_CLIENT_HEADER">): MiddlewareHandler {
  const min = parseMinVersions(cfg.MIN_CLIENT_VERSIONS); // a bad value stops the service at startup, not at the first request
  const required = cfg.REQUIRE_CLIENT_HEADER === "1";
  return async (c, next) => {
    c.header("X-Skjald-Api", API_VERSION);
    if (EXEMPT.has(c.req.path)) return next();
    const header = c.req.header("X-Skjald-Client");
    if (!header) {
      if (required) return c.json({ error: "Update Skjald: this client does not identify itself (X-Skjald-Client).", code: "upgrade_required", minVersion: null, platform: null }, 426);
      return next();
    }
    const slash = header.indexOf("/");
    const platform = (slash < 0 ? header : header.slice(0, slash)).trim().toLowerCase();
    const version = slash < 0 ? null : parseVersion(header.slice(slash + 1));
    const minVersion = min[platform];
    if (minVersion && version && compareVersions(version, parseVersion(minVersion)!) < 0) {
      log("info", "client_upgrade_required", { platform, version: header.slice(slash + 1).slice(0, 20), minVersion });
      return c.json({ error: "This version of Skjald is too old for Skjald Cloud. Update the app.", code: "upgrade_required", minVersion, platform }, 426);
    }
    return next();
  };
}
