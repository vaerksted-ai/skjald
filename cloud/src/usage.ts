import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { decide, RENEWAL_TOLERANCE_SQL, standing, type SubmitDecision } from "./tiers.js";
import type { ResultLine } from "./types.js";

/**
 * Usage in WORDS (contract v3). The worker calls `recordJobUsage` once when a job reaches `done` (the real count
 * replaces the reservation made at submit) and `releaseReservation` when it fails or is cancelled.
 */

/** Languages written without spaces: a "word" is about two characters. */
const UNSPACED = new Set(["zh", "ja", "th", "ko"]);
export const isUnspaced = (language: string | null | undefined): boolean => !!language && UNSPACED.has(language.toLowerCase().split(/[-_]/)[0]!);

/**
 * The word count of a transcript: whitespace-separated words, except for zh, ja, th and ko, where it is the number of
 * non-space characters divided by two (rounded up, so a one-character line still counts).
 */
export function countWords(lines: ResultLine[], language: string | null): number {
  if (isUnspaced(language)) {
    const chars = lines.reduce((n, l) => n + [...l.text.replace(/\s+/g, "")].length, 0);
    return Math.ceil(chars / 2);
  }
  return lines.reduce((n, l) => n + l.text.split(/\s+/).filter(Boolean).length, 0);
}

/** What a recording of this length is expected to come to: audio minutes x WORDS_PER_AUDIO_MINUTE (default 150). */
export const estimateWords = (audioSeconds: number, wordsPerMinute = 150): number => Math.max(1, Math.ceil((audioSeconds / 60) * wordsPerMinute));

/** The account's check at submit (and, with the real duration, in the worker). `excludeJobId`: the job's own reservation is not counted against it. */
export async function checkQuota(pool: Pool, cfg: Config, accountId: string, audioSeconds: number, now = new Date(), excludeJobId?: string): Promise<SubmitDecision & { reserveWords: number }> {
  const reserveWords = estimateWords(audioSeconds, cfg.WORDS_PER_AUDIO_MINUTE);
  const st = await standing(pool, cfg, accountId, now, excludeJobId);
  return { ...decide(st, reserveWords), reserveWords };
}

/** Worker, after the real duration is known: re-check against the real estimate and replace the reservation made from the upload size. */
export async function recheckJobQuota(pool: Pool, cfg: Config, jobId: string, audioSeconds: number, now = new Date()): Promise<SubmitDecision> {
  const { rows } = await pool.query("SELECT account_id FROM jobs WHERE id = $1", [jobId]);
  const accountId: string | null = rows[0]?.account_id ?? null;
  if (!accountId) return { ok: true }; // a static key: no quota
  const d = await checkQuota(pool, cfg, accountId, audioSeconds, now, jobId);
  if (d.ok) await pool.query("UPDATE jobs SET reserved_words = $2 WHERE id = $1", [jobId, d.reserveWords]);
  return d;
}

/**
 * Called once when a job reaches `done`. The real count replaces the reservation and is written to the usage table
 * (idempotent per job). It lands on the trial while the account has no live plan, else on the plan's period.
 * `accountId` null: looked up from the job (a static key has none, and counts nothing).
 */
export async function recordJobUsage(pool: Pool, cfg: Config, job: { id: string; accountId: string | null; words: number; audioSeconds: number; costUsd: number }, now = new Date()): Promise<void> {
  const accountId = job.accountId ?? ((await pool.query("SELECT account_id FROM jobs WHERE id = $1", [job.id])).rows[0]?.account_id as string | null | undefined) ?? null;
  await pool.query("UPDATE jobs SET words = $2, reserved_words = 0, finished_at = COALESCE(finished_at, $3) WHERE id = $1", [job.id, job.words, now]);
  if (!accountId) return;
  const onTrial = !(await pool.query(`SELECT 1 FROM subscriptions WHERE account_id = $1 AND status IN ('active','grace') AND tier_id IS NOT NULL AND period_end + ${RENEWAL_TOLERANCE_SQL} > $2 LIMIT 1`, [accountId, now])).rowCount;
  // Words past what the plan has left for the period come out of the top-up balance (what the plan gives goes first).
  let fromTopup = 0;
  if (!onTrial) {
    const st = await standing(pool, cfg, accountId, now, job.id);
    const topup = st.topupWords ?? 0;
    if (topup > 0) fromTopup = Math.min(topup, Math.max(0, job.words - Math.max(0, st.limitWords - topup - st.usedWords)));
  }
  await pool.query(
    `INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at, from_topup)
     SELECT $1,$2,$3,$4,$5,$6 WHERE EXISTS (SELECT 1 FROM accounts WHERE id = $2) ON CONFLICT (job_id) DO NOTHING`,
    [job.id, accountId, job.words, onTrial, now, fromTopup],
  );
}

/** A failed or cancelled job costs nothing: its reservation goes back. */
export async function releaseReservation(pool: Pool, jobId: string): Promise<void> {
  await pool.query("UPDATE jobs SET reserved_words = 0 WHERE id = $1", [jobId]);
}
