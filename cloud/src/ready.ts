import { execFile } from "node:child_process";
import { access, constants } from "node:fs/promises";
import type { Context } from "hono";
import type { Pool } from "./db.js";
import { diarizationStatus } from "./diarize.js";

/**
 * /health is liveness: the process answers. It never touches the database, so a Postgres blip does
 * not make the orchestrator restart a healthy process.
 * /ready is readiness: the service can really take a job (database reachable, ffmpeg
 * installed, DATA_DIR writable). It turns 503 as soon as shutdown starts, so a proxy stops sending
 * new uploads to an instance that is draining.
 */
let draining = false;
export const setDraining = () => void (draining = true);
export const isDraining = () => draining;

const probe = (bin: string) =>
  new Promise<boolean>((resolve) => {
    execFile(bin, ["-version"], { timeout: 5000 }, (err) => resolve(!err));
  });

// ffmpeg does not appear or vanish while running, so a positive answer is cached; a negative one is retried.
let toolsOk: { at: number } | null = null;
async function toolsPresent(): Promise<boolean> {
  if (toolsOk && Date.now() - toolsOk.at < 10 * 60_000) return true;
  const ok = await probe("ffmpeg"); // chunk.ts needs ffmpeg only (durations come from `ffmpeg -i`)
  toolsOk = ok ? { at: Date.now() } : null;
  return ok;
}

export interface Readiness {
  ready: boolean;
  checks: Record<"database" | "ffmpeg" | "dataDir" | "accepting", boolean>;
  /** Informational only: never affects `ready`. Speaker diarization needs its models (pnpm fetch-models). */
  diarization?: { enabled: boolean; modelsPresent: boolean; available: boolean };
}

export async function checkReady(pool: Pool, dataDir: string): Promise<Readiness> {
  const [database, ffmpeg, dataDirOk] = await Promise.all([
    pool.query("SELECT 1").then(
      () => true,
      () => false,
    ),
    toolsPresent(),
    access(dataDir, constants.W_OK).then(
      () => true,
      () => false,
    ),
  ]);
  const checks = { database, ffmpeg, dataDir: dataDirOk, accepting: !draining };
  return { ready: Object.values(checks).every(Boolean), checks, diarization: diarizationStatus() };
}

/** Never echoes an error message: the body is public, and a failed check is a boolean. */
export const readyHandler = (pool: Pool, dataDir: string) => async (c: Context) => {
  const r = await checkReady(pool, dataDir);
  return c.json(r, r.ready ? 200 : 503);
};
