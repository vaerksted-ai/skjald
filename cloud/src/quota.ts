import type { Config } from "./config.js";
import type { Pool } from "./db.js";

export interface Entitlement {
  periodAnchor: Date;
  expiresAt: Date | null;
  revoked: boolean;
}

export interface PlanState {
  plan: "cloud" | "none";
  /** Audio seconds already counted in the current window (plan period, or the trial). */
  usedSeconds: number;
  limitSeconds: number;
  periodStart: Date | null;
  periodEnd: Date | null;
  /** Null on a plan. */
  trialSecondsLeft: number | null;
  /** Seconds that may still be processed in this window. */
  remainingSeconds: number;
}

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

export const entitlementActive = (e: Entitlement | null, now: Date): boolean => !!e && !e.revoked && (e.expiresAt === null || e.expiresAt > now);

export async function loadEntitlement(pool: Pool, installId: string): Promise<Entitlement | null> {
  const { rows } = await pool.query("SELECT period_anchor, expires_at, revoked FROM entitlements WHERE install_id = $1", [installId]);
  const r = rows[0];
  return r ? { periodAnchor: r.period_anchor, expiresAt: r.expires_at, revoked: r.revoked } : null;
}

export async function planState(pool: Pool, cfg: Config, installId: string, now = new Date()): Promise<PlanState> {
  const ent = await loadEntitlement(pool, installId);
  if (entitlementActive(ent, now)) {
    const { start, end } = periodFor(ent!.periodAnchor, now);
    const { rows } = await pool.query("SELECT COALESCE(sum(audio_seconds),0) AS s FROM usage WHERE install_id = $1 AND NOT on_trial AND counted_at >= $2 AND counted_at < $3", [installId, start, end]);
    const used = Number(rows[0].s);
    return { plan: "cloud", usedSeconds: used, limitSeconds: cfg.PLAN_SECONDS_PER_PERIOD, periodStart: start, periodEnd: end, trialSecondsLeft: null, remainingSeconds: Math.max(0, cfg.PLAN_SECONDS_PER_PERIOD - used) };
  }
  const { rows } = await pool.query("SELECT COALESCE(sum(audio_seconds),0) AS s FROM usage WHERE install_id = $1 AND on_trial", [installId]);
  const used = Number(rows[0].s);
  const left = Math.max(0, cfg.TRIAL_SECONDS - used);
  return { plan: "none", usedSeconds: used, limitSeconds: cfg.TRIAL_SECONDS, periodStart: null, periodEnd: null, trialSecondsLeft: left, remainingSeconds: left };
}

/** Audio seconds already promised to this install's queued or running jobs (their estimates), so parallel uploads cannot overshoot. */
export async function inflightSeconds(pool: Pool, installId: string): Promise<number> {
  const { rows } = await pool.query("SELECT COALESCE(sum(est_seconds),0) AS s FROM jobs WHERE install_id = $1 AND status IN ('queued','transcribing','writing')", [installId]);
  return Number(rows[0].s);
}

export type SubmitDecision = { ok: true } | { ok: false; status: 402; code: "no_plan" | "quota_exceeded"; error: string };

/** Pure rule for the submit check (and the worker's re-check, with inflight = 0). */
export function decide(state: PlanState, wantSeconds: number, inflight: number): SubmitDecision {
  if (state.plan === "none" && state.remainingSeconds <= 0 && inflight <= 0) return { ok: false, status: 402, code: "no_plan", error: "The free trial is used up. Subscribe to Skjald Cloud to continue." };
  if (wantSeconds + inflight > state.remainingSeconds) {
    if (state.plan === "none" && state.remainingSeconds <= 0) return { ok: false, status: 402, code: "no_plan", error: "The free trial is used up. Subscribe to Skjald Cloud to continue." };
    return { ok: false, status: 402, code: "quota_exceeded", error: "This recording is longer than the time you have left" };
  }
  return { ok: true };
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

/**
 * Called once when a job reaches `done`: counts its real audio seconds against the install (trial or plan) and its
 * cost against the day. Idempotent per job. Skips an install that was erased meanwhile.
 */
export async function recordCompletion(pool: Pool, cfg: Config, jobId: string, installId: string | null, audioSeconds: number, costUsd: number, now = new Date()): Promise<void> {
  await addDailyCost(pool, costUsd, now);
  if (!installId) return;
  const ent = await loadEntitlement(pool, installId);
  const onTrial = !entitlementActive(ent, now);
  await pool.query(
    `INSERT INTO usage (job_id, install_id, audio_seconds, on_trial, counted_at)
     SELECT $1,$2,$3,$4,$5 WHERE EXISTS (SELECT 1 FROM installs WHERE id = $2) ON CONFLICT (job_id) DO NOTHING`,
    [jobId, installId, audioSeconds, onTrial, now],
  );
}
