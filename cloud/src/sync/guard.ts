import type { Context } from "hono";
import { hashToken } from "../auth.js";
import type { Ctx, Env } from "../context.js";
import { checkRate, recordRate } from "../ratelimit.js";
import { syncStanding, type SyncStanding } from "./entitlement.js";

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const TOUCH_MS = 60_000;

/** What a route needs. read: pull. write: push, keyring. export: export stream. erase: DELETE /v1/sync/data. enable: restart after sync_erased. */
export type Need = "read" | "write" | "export" | "erase" | "enable";

export interface Gate {
  accountId: string;
  deviceId: string;
  standing: SyncStanding;
}

type Fail = { res: Response };

/**
 * The checks every sync route shares, in the contract's order: account session (403 account_required), a registered device bound to
 * this session (400 device_required / 403 device_revoked), the synced copy still existing (410 sync_erased), then the plan
 * (402 no_plan / sync_frozen). Returns the failing Response, or the gate. Never logs object ids or device names.
 */
export async function syncGate(c: Context<Env>, ctx: Ctx, need: Need, limit?: { key: "sync_push" | "sync_pull"; max: number }): Promise<Gate | Fail> {
  const json = (body: Record<string, unknown>, status: 400 | 402 | 403 | 410 | 429) => ({ res: c.json(body, status) });
  const accountId = c.get("accountId");
  if (!accountId) return json({ error: "Sync needs a signed-in account; a static API key has none", code: "account_required" }, 403);

  const deviceId = c.req.header("x-skjald-device")?.trim().toLowerCase();
  if (!deviceId || !UUID.test(deviceId)) return json({ error: "Send X-Skjald-Device with the id of a registered device (POST /v1/devices)", code: "device_required" }, 400);
  const token = c.req.header("authorization")?.replace(/^Bearer\s+/i, "").trim() ?? "";
  const { rows } = await ctx.pool.query(
    `SELECT d.account_id, d.revoked_at, d.last_seen_at, d.sync_enabled_at, d.session_id, s.id AS current_session
       FROM devices d LEFT JOIN sessions s ON s.token_hash = $2 WHERE d.id = $1`,
    [deviceId, hashToken(token)],
  );
  const d = rows[0];
  // Another account's device, a revoked one, or one bound to a different (or no longer existing) session look the same: cut off.
  if (!d || d.account_id !== accountId || d.revoked_at || !d.session_id || d.session_id !== d.current_session) {
    return json({ error: "This device is no longer signed in to sync", code: "device_revoked" }, 403);
  }
  const now = ctx.now();
  if (!d.sync_enabled_at) await ctx.pool.query("UPDATE devices SET sync_enabled_at = $2, last_seen_at = $2 WHERE id = $1", [deviceId, now]);
  else if (now.getTime() - new Date(d.last_seen_at).getTime() > TOUCH_MS) await ctx.pool.query("UPDATE devices SET last_seen_at = $2 WHERE id = $1", [deviceId, now]);

  const standing = await syncStanding(ctx.pool, ctx.cfg, accountId, now);

  if (need !== "enable" && d.sync_enabled_at && standing.state?.erasedAt && new Date(d.sync_enabled_at) <= standing.state.erasedAt) {
    return json({ error: "The synced copy was deleted. Sync is off on this device; local data is kept.", code: "sync_erased" }, 410);
  }

  if (limit) {
    const key = `${limit.key}:${accountId}`; // ":<accountId>" suffix: swept by deleteAccount like the other per-account keys
    const r = await checkRate(ctx.pool, key, limit.max, 60, now);
    if (!r.ok) {
      c.header("Retry-After", String(r.retryAfter));
      return json({ error: "Too many sync requests", code: "rate_limited", retryAfterSeconds: r.retryAfter }, 429);
    }
    await recordRate(ctx.pool, key, now);
  }

  if (need === "erase" || need === "enable") return { accountId, deviceId, standing };
  if (standing.mode === "none") return json({ error: "Sync needs a Skjald Cloud plan", code: "no_plan" }, 402);
  if (standing.mode === "frozen") {
    const open = need === "export" ? now < standing.exportUntil : need === "read" && now < standing.frozenUntil;
    if (!open) {
      return json({ error: "Your plan has ended, so sync is paused. Your synced data is kept until the dates given.", code: "sync_frozen", frozenUntil: standing.frozenUntil.toISOString(), exportUntil: standing.exportUntil.toISOString() }, 402);
    }
  }
  return { accountId, deviceId, standing };
}

export const failed = (g: Gate | Fail): g is Fail => "res" in g;
