import { mkdir, rm } from "node:fs/promises";
import path from "node:path";
import pLimit from "./limit.js";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { chunkAudio, clipAudio, probeSeconds } from "./chunk.js";
import { normalizeLanguage } from "./languages.js";
import { stitch, type ChunkLines } from "./stitch.js";
import { writeOutcome } from "./outcome.js";
import type { OpenRouter } from "./openrouter.js";
import { JobRequest } from "./types.js";
import { fallbacksTotal, jobsInFlight, recordJob, workerHeartbeat } from "./metrics.js";
import { log } from "./log.js";
import { addDailyCost, decide, planState, recordCompletion } from "./quota.js";

interface Row {
  id: string;
  audio_path: string;
  request: unknown;
  install_id?: string | null;
}

/** Claims one queued job. SKIP LOCKED lets several instances share the table. */
async function claim(pool: Pool): Promise<Row | null> {
  const { rows } = await pool.query<Row>(
    `UPDATE jobs SET status = 'transcribing', updated_at = now()
     WHERE id = (SELECT id FROM jobs WHERE status = 'queued' ORDER BY created_at FOR UPDATE SKIP LOCKED LIMIT 1)
     RETURNING id, audio_path, request, install_id`,
  );
  return rows[0] ?? null;
}

export async function runJob(pool: Pool, or: OpenRouter, cfg: Config, row: Row): Promise<void> {
  const req = JobRequest.parse(row.request);
  const dir = path.join(cfg.DATA_DIR, row.id);
  let cost = 0;
  const meta: { model?: string; language?: string | null } = {}; // for metrics, also when the job fails
  try {
    const seconds = await probeSeconds(row.audio_path);
    // Real duration is known now: the submit check only had an estimate from the upload size.
    if (seconds > cfg.MAX_AUDIO_SECONDS) throw new Error("audio_too_long");
    if (row.install_id) {
      const d = decide(await planState(pool, cfg, row.install_id), seconds, 0);
      if (!d.ok) throw new Error("quota_exceeded");
    }
    await mkdir(dir, { recursive: true });

    // The language picks the model. "auto" is detected from a short clip, but only when some
    // language has its own route: otherwise the answer could not change anything.
    let language = req.language === "auto" ? null : normalizeLanguage(req.language);
    if (!language && or.routes.hasLanguageRoutes) {
      const clip = await clipAudio(row.audio_path, path.join(dir, "detect.mp3"), seconds);
      const d = await or.transcribe(or.routes.pick(null), clip.file, clip.length, null, []);
      cost += d.costUsd;
      language = d.language;
    }
    const route = or.routes.pick(language);
    const fallback = or.routes.pick(null);
    await pool.query("UPDATE jobs SET audio_seconds = $2, language = $3, model = $4 WHERE id = $1", [row.id, seconds, language, route.model]);
    meta.model = route.model;
    meta.language = language;

    const { chunks } = await chunkAudio(row.audio_path, path.join(dir, "chunks"), route.chunkSeconds, route.overlapSeconds, seconds);
    const done: ChunkLines[] = [];
    let fallbacks = 0;
    const limit = pLimit(cfg.TRANSCRIBE_CONCURRENCY);
    await Promise.all(
      chunks.map((c) =>
        limit(async () => {
          let r;
          try {
            r = await or.transcribe(route, c.file, c.length, language, req.vocabulary);
          } catch (e) {
            // A specialised model (a self-hosted worker) being down must not lose the meeting.
            if (route.key === "default") throw e;
            fallbacks++;
            fallbacksTotal.inc({ route: route.key });
            log("warn", "route_fallback", { id: row.id, route: route.key, error: (e as Error).message });
            r = await or.transcribe(fallback, c.file, c.length, language, req.vocabulary);
          }
          cost += r.costUsd;
          done.push({ offset: c.offset, lines: r.lines.map((l) => ({ ...l, start: l.start + c.offset, end: l.end + c.offset })) });
          // "Transcribed until" is the contiguous prefix, so a late early chunk never overstates progress.
          const have = new Set(done.map((d) => d.offset));
          let until = 0;
          for (const k of chunks) {
            if (!have.has(k.offset)) break;
            until = Math.min(seconds, k.offset + route.chunkSeconds);
          }
          await pool.query("UPDATE jobs SET transcribed_until = GREATEST(transcribed_until, $2), updated_at = now() WHERE id = $1", [row.id, until]);
        }),
      ),
    );
    const transcript = stitch(done);
    // The audio has done its job; it must not outlive the transcription.
    await rm(dir, { recursive: true, force: true });
    await pool.query("UPDATE jobs SET status = 'writing', transcript = $2, audio_path = NULL, transcribed_until = audio_seconds, cost_usd = $3 WHERE id = $1", [
      row.id,
      JSON.stringify(transcript),
      cost,
    ]);

    const { outcome, costUsd } = transcript.length ? await writeOutcome(or, transcript, req.summaryLanguage, route.outcomeModel) : { outcome: { summary: "", decisions: [], actions: [] }, costUsd: 0 };
    await pool.query(
      `UPDATE jobs SET status = 'done', outcome = $2, cost_usd = cost_usd + $3, updated_at = now(),
         expires_at = now() + make_interval(hours => $4) WHERE id = $1`,
      [row.id, JSON.stringify(outcome), costUsd, cfg.RESULT_TTL_HOURS],
    );
    await recordCompletion(pool, cfg, row.id, row.install_id ?? null, seconds, cost + costUsd);
    recordJob({ status: "done", model: route.model, language, audioSeconds: seconds, costUsd: cost + costUsd });
    log("info", "job_done", { id: row.id, audioSeconds: seconds, language, model: route.model, fallbacks, costUsd: cost + costUsd });
  } catch (e) {
    await rm(dir, { recursive: true, force: true }).catch(() => {});
    await pool.query(
      "UPDATE jobs SET status = 'failed', error = $2, audio_path = NULL, updated_at = now(), expires_at = now() + make_interval(hours => $3), cost_usd = $4 WHERE id = $1",
      [row.id, String((e as Error).message).slice(0, 500), cfg.RESULT_TTL_HOURS, cost],
    );
    // A failed job costs the person no quota, but the money it spent still counts toward the daily limit.
    await addDailyCost(pool, cost).catch(() => {});
    recordJob({ status: "failed", model: meta.model, language: meta.language, costUsd: cost });
    log("error", "job_failed", { id: row.id, model: meta.model ?? null, language: meta.language ?? null, costUsd: cost, error: (e as Error).message });
  }
}

export interface WorkerHandle {
  /**
   * Stops claiming jobs and waits for the one in flight. If it is still running after `graceMs`, it
   * is put back in the queue (when its audio is still on disk) so the next start picks it up, and
   * the promise resolves anyway. Safe to call twice.
   */
  (graceMs?: number): Promise<void>;
}

export function startWorker(pool: Pool, or: OpenRouter, cfg: Config): WorkerHandle {
  let stopped = false;
  let current: string | null = null;
  const loop = (async () => {
    // A job left 'transcribing' by a crash would never finish; requeue it if its audio survives.
    await pool.query("UPDATE jobs SET status = 'queued' WHERE status IN ('transcribing','writing') AND audio_path IS NOT NULL");
    await pool.query("UPDATE jobs SET status = 'failed', error = 'The service restarted while writing' WHERE status = 'writing' AND audio_path IS NULL");
    while (!stopped) {
      workerHeartbeat.setToCurrentTime();
      const row = await claim(pool).catch((e) => (log("error", "claim_failed", { error: (e as Error).message }), null));
      if (row) {
        current = row.id;
        jobsInFlight.set(1);
        try {
          await runJob(pool, or, cfg, row);
        } finally {
          current = null;
          jobsInFlight.set(0);
        }
      } else await new Promise((r) => setTimeout(r, 1500));
      await sweep(pool, cfg).catch(() => {});
    }
  })();
  return async (graceMs = 0) => {
    stopped = true;
    let timer: NodeJS.Timeout | undefined;
    const timedOut = await Promise.race([loop.then(() => false), new Promise<boolean>((r) => (timer = setTimeout(() => r(true), graceMs)))]);
    clearTimeout(timer);
    if (timedOut && current) {
      // Only a job still transcribing has its audio; one that is already writing the outcome finishes or is failed on restart.
      const { rowCount } = await pool.query("UPDATE jobs SET status = 'queued', updated_at = now() WHERE id = $1 AND status = 'transcribing' AND audio_path IS NOT NULL", [current]);
      log("warn", "job_requeued_on_shutdown", { id: current, requeued: rowCount === 1 });
    }
  };
}

/** Deletes expired results and their (already gone) audio directories. */
async function sweep(pool: Pool, cfg: Config): Promise<void> {
  const { rows } = await pool.query<{ id: string }>("DELETE FROM jobs WHERE expires_at < now() RETURNING id");
  for (const r of rows) await rm(path.join(cfg.DATA_DIR, r.id), { recursive: true, force: true });
}
