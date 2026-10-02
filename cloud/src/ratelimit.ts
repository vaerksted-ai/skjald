import type { Pool } from "./db.js";

/**
 * Sliding-window limiter over the `rate_events` table, so it holds across restarts and several instances.
 * Limitation: check-then-insert is not atomic, so a burst of parallel requests can exceed the limit by the burst size.
 * That is fine for abuse control; it is not a billing guarantee (quota is).
 */
export async function checkRate(pool: Pool, key: string, limit: number, windowSeconds: number, now = new Date()): Promise<{ ok: true } | { ok: false; retryAfter: number }> {
  const since = new Date(now.getTime() - windowSeconds * 1000);
  const { rows } = await pool.query("SELECT count(*)::int AS n, min(at) AS oldest FROM rate_events WHERE key = $1 AND at > $2", [key, since]);
  if (rows[0].n < limit) return { ok: true };
  const retry = Math.ceil((new Date(rows[0].oldest).getTime() + windowSeconds * 1000 - now.getTime()) / 1000);
  return { ok: false, retryAfter: Math.max(1, retry) };
}

export const recordRate = (pool: Pool, key: string, now = new Date()) => pool.query("INSERT INTO rate_events (key, at) VALUES ($1,$2)", [key, now]);

/** Drops events older than a day. Called opportunistically; the longest window is 24 h. */
export const pruneRate = (pool: Pool) => pool.query("DELETE FROM rate_events WHERE at < now() - interval '25 hours'");

/** Check then record in one call: false (with retryAfter) when `key` already has `limit` events in the window. */
export async function hit(pool: Pool, key: string, limit: number, windowSeconds: number, now = new Date()): Promise<{ ok: true } | { ok: false; retryAfter: number }> {
  const r = await checkRate(pool, key, limit, windowSeconds, now);
  if (r.ok) await recordRate(pool, key, now);
  return r;
}
