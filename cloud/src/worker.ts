import { existsSync } from "node:fs";
import { mkdir, rm } from "node:fs/promises";
import path from "node:path";
import pLimit from "./limit.js";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { chunkAudio, clipAudio, probeSeconds } from "./chunk.js";
import { normalizeLanguage } from "./languages.js";
import { stitch, type ChunkLines } from "./stitch.js";
import { cleanLines } from "./clean.js";
import { writeOutcome } from "./outcome.js";
import type { OpenRouter } from "./openrouter.js";
import { JobRequest } from "./types.js";
import { fallbacksTotal, jobLeaseExpiredTotal, jobsCancelledTotal, jobsInFlight, jobsRunning, recordJob, workerHeartbeat } from "./metrics.js";
import { log } from "./log.js";
import { addDailyCost } from "./quota.js";
import { assignSpeakers, diarize } from "./diarize.js";
import { countWords, recheckJobQuota, recordJobUsage, releaseReservation } from "./usage.js";
import { instanceIdOf } from "./instance.js";
import { accountMayUseHviske, type DanishEngine } from "./hviske.js";
import { hasSpeakersColumn, notifyTerminal, sweepOnce } from "./retention.js";

interface Row {
  id: string;
  audio_path: string;
  request: unknown;
  install_id?: string | null;
  account_id?: string | null;
}

/**
 * Jobs this process is running, so a cancel served by this process reaches the job at once (another instance's cancel arrives through
 * jobs.cancel_requested at the owner's next heartbeat). `reason` says why the signal fired: nothing (a plain failure), a client
 * cancel, a shutdown that ran out of grace (the job is requeued, not failed) or a lost lease (somebody else already ended it).
 */
interface Live {
  controller: AbortController;
  reason: "cancel" | "shutdown" | "lost" | null;
}
const live = new Map<string, Live>();

/** Stops a job this process is running. False when it is not running here. */
export function requestCancel(id: string, reason: "cancel" | "shutdown" | "lost" = "cancel"): boolean {
  const j = live.get(id);
  if (!j) return false;
  j.reason ??= reason;
  j.controller.abort(new Error(reason === "cancel" ? "cancelled" : reason));
  return true;
}

/**
 * Claims one queued job this instance may run: its own (it holds the audio) or a legacy row with no owner. SKIP LOCKED lets several
 * instances share the table; locked_by is set at upload, so an instance never takes a job whose audio is on another disk.
 */
async function claim(pool: Pool, instanceId: string): Promise<Row | null> {
  const { rows } = await pool.query<Row>(
    `UPDATE jobs SET status = 'transcribing', updated_at = now(), locked_by = $1, heartbeat_at = now()
     WHERE id = (SELECT id FROM jobs WHERE status = 'queued' AND (locked_by IS NULL OR locked_by = $1) ORDER BY created_at FOR UPDATE SKIP LOCKED LIMIT 1)
     RETURNING id, audio_path, request, install_id, to_jsonb(jobs)->>'account_id' AS account_id`,
    [instanceId],
  );
  return rows[0] ?? null;
}

/** Optional engines beside the general provider. `danish` is hviske on our own host (hviske.ts): dormant unless the licence fence allows it. */
export interface Engines {
  danish?: DanishEngine | null;
}

/** Chunking for hviske: the model takes about 30 s at a time. */
const HVISKE_CHUNK_SECONDS = 30;

export async function runJob(pool: Pool, or: OpenRouter, cfg: Config, row: Row, engines: Engines = {}): Promise<void> {
  const req = JobRequest.parse(row.request);
  // Read from the raw request: the field belongs to the submit schema, and an absent one means on.
  const wantsSpeakers = (row.request as { diarize?: unknown } | null)?.diarize !== false;
  const dir = path.join(cfg.DATA_DIR, row.id);
  const ctl: Live = { controller: new AbortController(), reason: null };
  const signal = ctl.controller.signal;
  live.set(row.id, ctl);
  let cost = 0;
  const meta: { model?: string; language?: string | null } = {}; // for metrics, also when the job fails
  const accountId = row.account_id ?? null;
  try {
    const seconds = await probeSeconds(row.audio_path);
    signal.throwIfAborted();
    // Real duration is known now: the submit check only had an estimate from the upload size.
    if (seconds > cfg.MAX_AUDIO_SECONDS) throw new Error("audio_too_long");
    // Words (usage.ts): the account's tier or trial must still fit this job's estimate from the real duration; its reservation is updated.
    if (!(await recheckJobQuota(pool, cfg, row.id, seconds)).ok) throw new Error("quota_exceeded");
    await mkdir(dir, { recursive: true });

    // The language picks the model. "auto" is detected from a short clip, but only when some
    // language has its own route: otherwise the answer could not change anything.
    let language = req.language === "auto" ? null : normalizeLanguage(req.language);
    // hviske is a route only for an account the licence fence allows; asking for it also makes language detection worth a call.
    const hviskeAllowed = !!engines.danish && (await accountMayUseHviske(pool, cfg, accountId));
    signal.throwIfAborted();
    if (!language && (or.routes.hasLanguageRoutes || hviskeAllowed)) {
      const clip = await clipAudio(row.audio_path, path.join(dir, "detect.mp3"), seconds);
      const d = await or.transcribe(or.routes.pick(null), clip.file, clip.length, null, [], signal);
      cost += d.costUsd;
      language = d.language;
    }
    const providerRoute = or.routes.pick(language);
    const useHviske = hviskeAllowed && language === "da";
    const danish = useHviske ? engines.danish! : null;
    const route = danish ? { ...providerRoute, chunkSeconds: HVISKE_CHUNK_SECONDS, overlapSeconds: cfg.CHUNK_OVERLAP_SECONDS } : providerRoute;
    const fallback = or.routes.pick(null);
    await pool.query("UPDATE jobs SET audio_seconds = $2, language = $3, model = $4 WHERE id = $1", [row.id, seconds, language, danish ? danish.model : route.model]);
    meta.model = danish ? danish.model : route.model;
    meta.language = language;

    // Speakers come from the audio itself, in parallel with transcription. A failure or a null result never fails the job.
    const diarizing = wantsSpeakers
      ? diarize(row.audio_path, { durationSeconds: seconds, signal, speakerCount: req.speakerCount ?? null }).catch((e) => {
          if (!signal.aborted) log("warn", "diarize_failed", { id: row.id, error: (e as Error).message });
          return null;
        })
      : Promise.resolve(null);

    const { chunks } = await chunkAudio(row.audio_path, path.join(dir, "chunks"), route.chunkSeconds, route.overlapSeconds, seconds);
    const done: ChunkLines[] = [];
    let fallbacks = 0;
    let hviskeChunks = 0;
    let hviskeFailures = 0; // after two in one job the engine is not tried again for it: the rest goes straight to the provider
    const limit = pLimit(cfg.TRANSCRIBE_CONCURRENCY);
    const transcribing = Promise.all(
      chunks.map((c) =>
        limit(async () => {
          signal.throwIfAborted(); // between chunks: a cancel (or a sibling's failure) stops the rest from starting
          let r;
          try {
            if (danish && hviskeFailures < 2) {
              try {
                const h = await danish.transcribe(c.file, signal);
                hviskeChunks++;
                const text = h.text.trim();
                // Same shape as a text-only provider: one line spanning the chunk, free of cost (our own host).
                r = { lines: text ? [{ start: 0, end: c.length, speaker: null, text }] : [], costUsd: 0, language: "da" };
              } catch (e) {
                if (signal.aborted) throw e;
                hviskeFailures++;
                fallbacks++;
                fallbacksTotal.inc({ route: "hviske" });
                log("warn", "route_fallback", { id: row.id, route: "hviske", error: (e as Error).message }); // never the text
                r = await or.transcribe(providerRoute, c.file, c.length, language, req.vocabulary, signal);
              }
            } else r = await or.transcribe(route, c.file, c.length, language, req.vocabulary, signal);
          } catch (e) {
            // A specialised model (a self-hosted worker) being down must not lose the meeting.
            if (route.key === "default" || signal.aborted) throw e;
            fallbacks++;
            fallbacksTotal.inc({ route: route.key });
            log("warn", "route_fallback", { id: row.id, route: route.key, error: (e as Error).message });
            r = await or.transcribe(fallback, c.file, c.length, language, req.vocabulary, signal);
          }
          cost += r.costUsd;
          done.push({ offset: c.offset, lines: cleanLines(r.lines, req.vocabulary).map((l) => ({ ...l, start: l.start + c.offset, end: l.end + c.offset })) });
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
    ).catch((e) => {
      ctl.controller.abort(e); // stops the diarizer and the chunks still waiting for a slot
      throw e;
    });
    const [, dz] = await Promise.all([transcribing, diarizing]);
    signal.throwIfAborted();
    let transcript = stitch(done);
    let speakers: unknown = null;
    if (dz && dz.turns.length) {
      transcript = assignSpeakers(transcript, dz.turns);
      speakers = dz.speakers;
    }
    // Which engine heard the audio, for the person (the result says it) and for the ledger. Only when hviske was in play.
    const transcribedBy = danish ? (hviskeChunks === 0 ? "provider" : hviskeChunks === chunks.length ? "hviske" : "mixed") : null;
    if (transcribedBy) {
      await pool.query("UPDATE jobs SET transcribed_by = $2, model = $3 WHERE id = $1", [row.id, transcribedBy, transcribedBy === "provider" ? providerRoute.model : danish!.model]);
      meta.model = transcribedBy === "provider" ? providerRoute.model : danish!.model;
    }
    // The audio has done its job; it must not outlive the transcription.
    await rm(dir, { recursive: true, force: true });
    await pool.query("UPDATE jobs SET status = 'writing', transcript = $2, audio_path = NULL, transcribed_until = audio_seconds, cost_usd = $3 WHERE id = $1", [
      row.id,
      JSON.stringify(transcript),
      cost,
    ]);
    if (speakers && (await hasSpeakersColumn(pool))) await pool.query("UPDATE jobs SET speakers = $2 WHERE id = $1", [row.id, JSON.stringify(speakers)]);

    const { outcome, costUsd } = transcript.length
      ? await writeOutcome(or, transcript, req.summaryLanguage, route.outcomeModel, signal, req.attendees)
      : { outcome: { summary: "", decisions: [], actions: [] }, costUsd: 0 };
    signal.throwIfAborted();
    // NOT cancel_requested closes the race with a DELETE that arrived after the last check: a cancelled job counts nothing.
    const fin = await pool.query(
      `UPDATE jobs SET status = 'done', outcome = $2, cost_usd = cost_usd + $3, updated_at = now(), finished_at = now(),
         expires_at = now() + make_interval(hours => $4) WHERE id = $1 AND NOT cancel_requested`,
      [row.id, JSON.stringify(outcome), costUsd, cfg.RESULT_TTL_HOURS],
    );
    if (!fin.rowCount) {
      ctl.reason ??= "cancel";
      throw new Error("cancelled");
    }
    await addDailyCost(pool, cost + costUsd).catch(() => {});
    try {
      await recordJobUsage(pool, cfg, { id: row.id, accountId, words: countWords(transcript, language), audioSeconds: seconds, costUsd: cost + costUsd });
    } catch (e) {
      log("error", "usage_record_failed", { id: row.id, error: (e as Error).message }); // the job is done; the person gets the result
    }
    recordJob({ status: "done", model: meta.model ?? route.model, language, audioSeconds: seconds, costUsd: cost + costUsd });
    log("info", "job_done", { id: row.id, audioSeconds: seconds, language, model: meta.model, transcribedBy, fallbacks, costUsd: cost + costUsd });
    notifyTerminal(pool, { id: row.id, accountId }, "done");
  } catch (e) {
    if (ctl.reason === "shutdown") {
      // The stop handler requeues this job, so the upload must survive; only the scratch files go.
      await Promise.all([rm(path.join(dir, "chunks"), { recursive: true, force: true }), rm(path.join(dir, "detect.mp3"), { force: true })]).catch(() => {});
    } else await rm(dir, { recursive: true, force: true }).catch(() => {});
    if (ctl.reason === "shutdown" || ctl.reason === "lost") {
      // The stop handler requeues a shutdown; a lost lease means another instance already ended this job. Write nothing.
      log("warn", "job_stopped", { id: row.id, reason: ctl.reason });
    } else if (ctl.reason === "cancel") {
      await pool.query(
        "UPDATE jobs SET status = 'cancelled', audio_path = NULL, transcript = NULL, outcome = NULL, content_purged_at = now(), finished_at = now(), updated_at = now(), expires_at = now() + make_interval(hours => $2), cost_usd = $3 WHERE id = $1",
        [row.id, cfg.RESULT_TTL_HOURS, cost],
      );
      await addDailyCost(pool, cost).catch(() => {});
      await releaseReservation(pool, row.id).catch((er) => log("error", "release_reservation_failed", { id: row.id, error: (er as Error).message }));
      jobsCancelledTotal.inc();
      log("info", "job_cancelled", { id: row.id, was: "running", costUsd: cost });
      notifyTerminal(pool, { id: row.id, accountId }, "cancelled");
    } else {
      await pool.query(
        "UPDATE jobs SET status = 'failed', error = $2, audio_path = NULL, updated_at = now(), finished_at = now(), expires_at = now() + make_interval(hours => $3), cost_usd = $4 WHERE id = $1 AND status <> 'cancelled'",
        [row.id, String((e as Error).message).slice(0, 500), cfg.RESULT_TTL_HOURS, cost],
      );
      // A failed job costs the person no quota, but the money it spent still counts toward the daily limit.
      await addDailyCost(pool, cost).catch(() => {});
      await releaseReservation(pool, row.id).catch((er) => log("error", "release_reservation_failed", { id: row.id, error: (er as Error).message }));
      recordJob({ status: "failed", model: meta.model, language: meta.language, costUsd: cost });
      log("error", "job_failed", { id: row.id, model: meta.model ?? null, language: meta.language ?? null, costUsd: cost, error: (e as Error).message });
      notifyTerminal(pool, { id: row.id, accountId }, "failed");
    }
  } finally {
    live.delete(row.id);
  }
}

/**
 * Startup: this instance's own jobs left running by a crash or a stop go back in the queue if their audio survives, else they fail.
 * Other instances' jobs are never touched (they heartbeat; if their owner is gone the orphan sweep fails them after
 * ORPHAN_FAIL_AFTER_MINUTES). Legacy rows with no owner (from before leases) are adopted as ours.
 */
export async function recoverOwnJobs(pool: Pool, cfg: Config, instanceId: string): Promise<{ requeued: number; failed: number }> {
  const { rows } = await pool.query<{ id: string; status: string; audio_path: string | null; account_id: string | null }>(
    "SELECT id, status, audio_path, to_jsonb(jobs)->>'account_id' AS account_id FROM jobs WHERE (locked_by = $1 OR locked_by IS NULL) AND status IN ('transcribing','writing')",
    [instanceId],
  );
  let requeued = 0;
  let failed = 0;
  for (const r of rows) {
    if (r.audio_path && existsSync(r.audio_path)) {
      await pool.query("UPDATE jobs SET status = 'queued', locked_by = $2, heartbeat_at = NULL, updated_at = now() WHERE id = $1 AND status IN ('transcribing','writing')", [r.id, instanceId]);
      jobLeaseExpiredTotal.inc();
      requeued++;
      continue;
    }
    // Writing the outcome has no audio left to redo; transcribing with the audio gone cannot be redone either.
    const error = r.status === "writing" ? "The service restarted while writing" : "audio_lost";
    await pool.query("UPDATE jobs SET status = 'failed', error = $2, audio_path = NULL, finished_at = now(), updated_at = now(), expires_at = now() + make_interval(hours => $3) WHERE id = $1", [r.id, error, cfg.RESULT_TTL_HOURS]);
    await releaseReservation(pool, r.id).catch(() => {});
    notifyTerminal(pool, { id: r.id, accountId: r.account_id ?? null }, "failed");
    jobLeaseExpiredTotal.inc();
    failed++;
  }
  if (requeued || failed) log("warn", "own_jobs_recovered", { instance: instanceId, requeued, failed });
  return { requeued, failed };
}

export interface WorkerHandle {
  /**
   * Stops claiming jobs and waits for the ones in flight. Any still running after `graceMs` is put back in the queue (when its
   * audio is still on disk) so the next start of this instance picks it up, and the promise resolves anyway. Safe to call twice.
   */
  (graceMs?: number): Promise<void>;
}

export function startWorker(pool: Pool, or: OpenRouter, cfg: Config, opts: { instanceId?: string; danish?: DanishEngine | null } = {}): WorkerHandle {
  const me = opts.instanceId ?? instanceIdOf(cfg);
  const running = new Map<string, Promise<void>>();
  let stopped = false;
  let wake: (() => void) | null = null;
  const sleep = (ms: number) =>
    new Promise<void>((resolve) => {
      const t = setTimeout(done, ms);
      function done() {
        clearTimeout(t);
        wake = null;
        resolve();
      }
      wake = done;
    });
  const gauges = () => {
    jobsInFlight.set(running.size);
    jobsRunning.set(running.size);
  };

  // One heartbeat for every job this instance runs; it also carries cancellations made on other instances.
  const beat = async () => {
    const ids = [...running.keys()];
    if (!ids.length) return;
    try {
      const { rows } = await pool.query<{ id: string; cancel_requested: boolean }>(
        "UPDATE jobs SET heartbeat_at = now() WHERE id = ANY($1::uuid[]) AND locked_by = $2 AND status IN ('transcribing','writing') RETURNING id, cancel_requested",
        [ids, me],
      );
      const alive = new Set(rows.map((r) => r.id));
      for (const r of rows) if (r.cancel_requested) requestCancel(r.id, "cancel");
      for (const id of ids) if (!alive.has(id)) requestCancel(id, "lost"); // ended elsewhere (orphan sweep): stop wasting provider calls
    } catch (e) {
      log("error", "heartbeat_failed", { error: (e as Error).message });
    }
  };
  const heartbeatTimer = setInterval(beat, Math.max(50, (cfg.LEASE_SECONDS * 1000) / 3));
  heartbeatTimer.unref();
  const sweepTimer = setInterval(() => void sweepOnce(pool, cfg), cfg.SWEEP_INTERVAL_SECONDS * 1000);
  sweepTimer.unref();

  const start = (row: Row) => {
    const p = runJob(pool, or, cfg, row, { danish: opts.danish })
      .catch((e) => log("error", "job_crashed", { id: row.id, error: (e as Error).message }))
      .finally(() => {
        running.delete(row.id);
        gauges();
        wake?.(); // a slot is free
      });
    running.set(row.id, p);
    gauges();
    void beat(); // picks up a cancel that raced the claim
  };

  const loop = (async () => {
    log("info", "worker_started", { instance: me, concurrency: cfg.WORKER_CONCURRENCY, leaseSeconds: cfg.LEASE_SECONDS });
    await recoverOwnJobs(pool, cfg, me).catch((e) => log("error", "recover_failed", { error: (e as Error).message }));
    await sweepOnce(pool, cfg);
    while (!stopped) {
      workerHeartbeat.setToCurrentTime();
      if (running.size >= cfg.WORKER_CONCURRENCY) {
        await sleep(cfg.WORKER_POLL_MS);
        continue;
      }
      const row = await claim(pool, me).catch((e) => (log("error", "claim_failed", { error: (e as Error).message }), null));
      if (row) start(row); // not awaited: the next claim happens at once, up to WORKER_CONCURRENCY
      else await sleep(cfg.WORKER_POLL_MS);
    }
  })();

  return async (graceMs = 0) => {
    stopped = true;
    wake?.();
    let timer: NodeJS.Timeout | undefined;
    const settled = (async () => {
      await loop;
      await Promise.all(running.values());
      return false;
    })();
    const timedOut = await Promise.race([settled, new Promise<boolean>((r) => (timer = setTimeout(() => r(true), graceMs)))]);
    clearTimeout(timer);
    if (timedOut) {
      const ids = [...running.keys()];
      for (const id of ids) requestCancel(id, "shutdown"); // stop the work; the rows go back to the queue below
      await Promise.race([Promise.allSettled([...running.values()]), new Promise((r) => setTimeout(r, 3000))]);
      // Only a job still transcribing has its audio; one that is already writing the outcome is failed by its owner's next start.
      const { rowCount } = await pool.query(
        "UPDATE jobs SET status = 'queued', heartbeat_at = NULL, updated_at = now() WHERE id = ANY($1::uuid[]) AND status = 'transcribing' AND audio_path IS NOT NULL",
        [ids],
      );
      log("warn", "jobs_requeued_on_shutdown", { ids, requeued: rowCount });
    }
    clearInterval(heartbeatTimer);
    clearInterval(sweepTimer);
  };
}
