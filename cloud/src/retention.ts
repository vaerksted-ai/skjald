import { readdir, rm } from "node:fs/promises";
import path from "node:path";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { jobLeaseExpiredTotal, jobsCancelledTotal } from "./metrics.js";
import { log } from "./log.js";
import { notifyJobFinished } from "./push.js";
import { releaseReservation } from "./usage.js";

/**
 * Retention and job end-of-life (contract v3, "Rights and retention"). Owner: S3.
 *
 * What the service keeps after a job: the ROW, as the usage ledger (id, account_id, status, audio_seconds, words, cost_usd, model,
 * language, created_at, finished_at). Content is deleted: transcript, outcome, speakers, the request's vocabulary and markers, the
 * audio path (and any file). `content_purged_at` says so, and every read path must answer 410 for a purged job, never the row's content.
 */

const TERMINAL = ["done", "failed", "cancelled"] as const;
export type Terminal = (typeof TERMINAL)[number];

const speakersColumn = new WeakMap<Pool, boolean>();
/** jobs.speakers is added by the diarization migration (401); the purge must work with or without it. */
export async function hasSpeakersColumn(pool: Pool): Promise<boolean> {
  if (speakersColumn.get(pool)) return true;
  const { rowCount } = await pool.query("SELECT 1 FROM information_schema.columns WHERE table_name = 'jobs' AND column_name = 'speakers' AND table_schema = current_schema()");
  const has = rowCount === 1;
  if (has) speakersColumn.set(pool, true);
  return has;
}

/** SET list that drops a job's content. Never touches the ledger columns. */
async function purgeSet(pool: Pool): Promise<string> {
  const speakers = (await hasSpeakersColumn(pool)) ? "speakers = NULL, " : "";
  return `transcript = NULL, outcome = NULL, ${speakers}request = request - 'vocabulary' - 'markersMs', audio_path = NULL, content_purged_at = COALESCE(content_purged_at, now())`;
}

/** Fire and forget: push must never delay or fail the worker. */
export function notifyTerminal(pool: Pool, job: { id: string; accountId: string | null }, status: Terminal): void {
  Promise.resolve()
    .then(() => notifyJobFinished(pool, job, status))
    .catch((e) => log("warn", "push_notify_failed", { id: job.id, error: (e as Error).message }));
}

const rmDir = (cfg: Config, id: string) => rm(path.join(cfg.DATA_DIR, id), { recursive: true, force: true }).catch(() => {});

/**
 * DELETE /v1/jobs/{id}. Queued: cancelled at once. Running: the owner is told (flag in the table, and directly when this process owns it)
 * and stops at its next chunk boundary or in-flight call. Finished: content purged, ledger row kept.
 */
export async function deleteJob(
  pool: Pool,
  cfg: Config,
  id: string,
  appId: string,
  cancelLocal: (id: string) => boolean,
): Promise<"none" | "cancelled" | "cancelling" | "purged"> {
  const set = await purgeSet(pool);
  const q = await pool.query<{ account_id: string | null }>(
    `UPDATE jobs SET status = 'cancelled', ${set}, finished_at = now(), updated_at = now(), expires_at = now() + make_interval(hours => $3)
     WHERE id = $1 AND app_id = $2 AND status = 'queued' RETURNING to_jsonb(jobs)->>'account_id' AS account_id`,
    [id, appId, cfg.RESULT_TTL_HOURS],
  );
  if (q.rowCount) {
    await rmDir(cfg, id); // the audio is on this instance's disk when it received the upload; otherwise its owner's sweep removes it
    await releaseReservation(pool, id).catch((e) => log("error", "release_reservation_failed", { id, error: (e as Error).message }));
    jobsCancelledTotal.inc();
    log("info", "job_cancelled", { id, was: "queued" });
    notifyTerminal(pool, { id, accountId: q.rows[0]!.account_id ?? null }, "cancelled");
    return "cancelled";
  }
  const run = await pool.query("UPDATE jobs SET cancel_requested = true WHERE id = $1 AND app_id = $2 AND status IN ('transcribing','writing')", [id, appId]);
  if (run.rowCount) {
    cancelLocal(id);
    log("info", "job_cancel_requested", { id });
    return "cancelling";
  }
  const done = await pool.query(`UPDATE jobs SET ${set} WHERE id = $1 AND app_id = $2 AND status IN ('done','failed','cancelled')`, [id, appId]);
  if (done.rowCount) {
    await rmDir(cfg, id);
    return "purged";
  }
  // Raced with the worker taking the job between our first two statements.
  const again = await pool.query("UPDATE jobs SET cancel_requested = true WHERE id = $1 AND app_id = $2 AND status IN ('transcribing','writing')", [id, appId]);
  if (again.rowCount) {
    cancelLocal(id);
    return "cancelling";
  }
  return "none";
}

/** Content of every job past its expires_at. Returns how many were purged. */
export async function purgeExpired(pool: Pool, cfg: Config): Promise<number> {
  const set = await purgeSet(pool);
  const { rows } = await pool.query<{ id: string }>(`UPDATE jobs SET ${set} WHERE content_purged_at IS NULL AND expires_at < now() RETURNING id`);
  for (const r of rows) await rmDir(cfg, r.id);
  return rows.length;
}

/**
 * A `receiving` row older than an hour is an upload that died with its server (the reservation already stopped counting after an hour,
 * see tiers.HOLDING). The row and its upload directory are removed. Returns how many.
 */
export async function purgeDeadUploads(pool: Pool, cfg: Config): Promise<number> {
  const { rows } = await pool.query<{ id: string }>("DELETE FROM jobs WHERE status = 'receiving' AND created_at < now() - interval '1 hour' RETURNING id");
  for (const r of rows) await rmDir(cfg, r.id);
  return rows.length;
}

/** Ledger rows are kept LEDGER_RETENTION_MONTHS, then deleted. Only finished jobs: a stuck running job is the orphan sweep's business. */
export async function purgeLedger(pool: Pool, cfg: Config): Promise<number> {
  const { rows } = await pool.query<{ id: string }>(
    "DELETE FROM jobs WHERE status IN ('done','failed','cancelled') AND created_at < now() - make_interval(months => $1) RETURNING id",
    [cfg.LEDGER_RETENTION_MONTHS],
  );
  for (const r of rows) await rmDir(cfg, r.id);
  return rows.length;
}

/**
 * A running job whose owner has been silent ORPHAN_FAIL_AFTER_MINUTES fails with `instance_lost` (or is cancelled if the client had asked),
 * and its quota reservation is released.
 */
export async function failOrphans(pool: Pool, cfg: Config): Promise<number> {
  const { rows } = await pool.query<{ id: string; status: string; account_id: string | null }>(
    `UPDATE jobs SET status = CASE WHEN cancel_requested THEN 'cancelled' ELSE 'failed' END,
                     error = CASE WHEN cancel_requested THEN NULL ELSE 'instance_lost' END,
                     audio_path = NULL, finished_at = now(), updated_at = now(), expires_at = now() + make_interval(hours => $2)
     WHERE status IN ('transcribing','writing') AND COALESCE(heartbeat_at, updated_at) < now() - make_interval(secs => $1)
     RETURNING id, status, to_jsonb(jobs)->>'account_id' AS account_id`,
    [cfg.ORPHAN_FAIL_AFTER_MINUTES * 60, cfg.RESULT_TTL_HOURS],
  );
  for (const r of rows) {
    jobLeaseExpiredTotal.inc();
    if (r.status === "cancelled") jobsCancelledTotal.inc();
    await rmDir(cfg, r.id);
    await releaseReservation(pool, r.id).catch((e) => log("error", "release_reservation_failed", { id: r.id, error: (e as Error).message }));
    log("error", "job_instance_lost", { id: r.id, outcome: r.status });
    notifyTerminal(pool, { id: r.id, accountId: r.account_id ?? null }, r.status === "cancelled" ? "cancelled" : "failed");
  }
  return rows.length;
}

/** Audio directories of jobs that finished or were cancelled (by a request another instance served) are removed. A dir with no row yet is an upload in progress: left alone. */
async function sweepLocalDirs(pool: Pool, cfg: Config): Promise<void> {
  const names = (await readdir(cfg.DATA_DIR).catch(() => [])).filter((n) => /^[0-9a-f-]{36}$/.test(n));
  if (!names.length) return;
  const { rows } = await pool.query<{ id: string }>("SELECT id FROM jobs WHERE id = ANY($1::uuid[]) AND status IN ('done','failed','cancelled')", [names]);
  for (const r of rows) await rmDir(cfg, r.id);
}

/** One retention pass: expired content, old ledger rows, orphans, leftover audio. Errors are logged, never thrown. */
export async function sweepOnce(pool: Pool, cfg: Config): Promise<void> {
  for (const [name, fn] of [
    ["purge_expired", purgeExpired],
    ["purge_ledger", purgeLedger],
    ["fail_orphans", failOrphans],
    ["purge_dead_uploads", purgeDeadUploads],
  ] as const) {
    try {
      const n = await fn(pool, cfg);
      if (n) log("info", "sweep", { step: name, rows: n });
    } catch (e) {
      log("error", "sweep_failed", { step: name, error: (e as Error).message });
    }
  }
  await sweepLocalDirs(pool, cfg).catch((e) => log("error", "sweep_failed", { step: "local_dirs", error: (e as Error).message }));
}
