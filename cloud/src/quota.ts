import type { Config } from "./config.js";
import type { Pool } from "./db.js";

// Time arithmetic, the upload-size estimate and the daily cost kill switch. What a person may use (tiers, words,
// subscriptions) is in tiers.ts, usage.ts and subscriptions.ts.


/** anchor + n calendar months in UTC, day clamped to the month's length (Jan 31 + 1 month = Feb 28/29). */
export function addMonthsUtc(anchor: Date, n: number): Date {
  const y = anchor.getUTCFullYear();
  const m = anchor.getUTCMonth() + n;
  const last = new Date(Date.UTC(y, m + 1, 0)).getUTCDate();
  return new Date(Date.UTC(y, m, Math.min(anchor.getUTCDate(), last), anchor.getUTCHours(), anchor.getUTCMinutes(), anchor.getUTCSeconds(), anchor.getUTCMilliseconds()));
}

/** The monthly window of the subscription that contains `now`, aligned to its original purchase date. */
export function periodFor(anchor: Date, now: Date): { start: Date; end: Date } {
  let n = (now.getUTCFullYear() - anchor.getUTCFullYear()) * 12 + (now.getUTCMonth() - anchor.getUTCMonth());
  if (n < 0) n = 0;
  while (n > 0 && addMonthsUtc(anchor, n) > now) n--;
  while (addMonthsUtc(anchor, n + 1) <= now) n++;
  return { start: addMonthsUtc(anchor, n), end: addMonthsUtc(anchor, n + 1) };
}

export const estimateSeconds = (bytes: number, cfg: Config) => (bytes * 8) / cfg.ESTIMATE_BITRATE_BPS;

const utcDay = (d: Date) => d.toISOString().slice(0, 10);

export async function dailyCostUsd(pool: Pool, now = new Date()): Promise<number> {
  const { rows } = await pool.query("SELECT usd FROM daily_cost WHERE day = $1", [utcDay(now)]);
  return rows[0] ? Number(rows[0].usd) : 0;
}

export async function addDailyCost(pool: Pool, usd: number, now = new Date()): Promise<void> {
  if (!(usd > 0)) return;
  await pool.query("INSERT INTO daily_cost (day, usd) VALUES ($1,$2) ON CONFLICT (day) DO UPDATE SET usd = daily_cost.usd + $2", [utcDay(now), usd]);
}

/** Seconds until the next UTC midnight, for Retry-After on a capacity 503. */
export const secondsToUtcMidnight = (now = new Date()) => Math.max(1, Math.ceil((Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() + 1) - now.getTime()) / 1000));
