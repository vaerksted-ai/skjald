import { spawn, type ChildProcess } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { log } from "./log.js";
import { diarizeSeconds } from "./metrics.js";
import type { ResultLine } from "./types.js";
import { EMBEDDING_MODEL_NAME } from "./diarize-core.js";

export interface SpeakerTurn {
  start: number;
  end: number;
  speaker: string;
}
export interface SpeakerInfo {
  id: string;
  seconds: number;
  /** L2-normalised average embedding of this speaker. `[]` when the speaker spoke under 1.5 s (like the app, no embedding then). */
  embedding: number[];
  embeddingModel: string;
}
export interface DiarizeResult {
  turns: SpeakerTurn[];
  speakers: SpeakerInfo[];
}

/**
 * Speaker diarization with the SAME models and post-processing as the app (see diarize-core.ts):
 * pyannote segmentation 3.0 + NeMo TitaNet small through sherpa-onnx. The heavy part runs in a child
 * process (diarize-worker) behind a semaphore of DIARIZE_CONCURRENCY.
 *
 * Env: DIARIZE_ENABLED (1), DIARIZE_CONCURRENCY (1), DIARIZE_MAX_SECONDS (14400), MODELS_DIR (./models),
 *      DIARIZE_THREADS (1, sherpa threads per run), DIARIZE_EMBED_MAX_SECONDS (600),
 *      DIARIZE_WINDOW_SECONDS (1200, audio diarized at once: memory follows this, not the recording's length).
 */
const here = path.dirname(fileURLToPath(import.meta.url));
const SEG_FILE = path.join("sherpa-onnx-pyannote-segmentation-3-0", "model.onnx");
const EMB_FILE = "nemo_en_titanet_small.onnx";

const enabled = () => (process.env.DIARIZE_ENABLED ?? "1") !== "0" && (process.env.DIARIZE_ENABLED ?? "1").toLowerCase() !== "false";
const modelsDir = () => path.resolve(process.env.MODELS_DIR || "./models");
const maxSeconds = () => Number(process.env.DIARIZE_MAX_SECONDS || 14400);
const concurrency = () => Math.max(1, Math.floor(Number(process.env.DIARIZE_CONCURRENCY || 1)));

export function modelsPresent(dir = modelsDir()): boolean {
  return existsSync(path.join(dir, SEG_FILE)) && existsSync(path.join(dir, EMB_FILE));
}

/** For /ready: informational, never makes the service unready. */
export function diarizationStatus(): { enabled: boolean; modelsPresent: boolean; available: boolean } {
  const on = enabled();
  const present = modelsPresent();
  return { enabled: on, modelsPresent: present, available: on && present };
}

let warnedMissing = false;

// A tiny FIFO semaphore: at most `concurrency()` workers at once.
let running = 0;
const waiters: Array<() => void> = [];
async function acquire(signal?: AbortSignal): Promise<boolean> {
  if (running < concurrency()) {
    running++;
    return true;
  }
  return new Promise<boolean>((resolve) => {
    const onAbort = () => {
      const i = waiters.indexOf(go);
      if (i >= 0) waiters.splice(i, 1);
      resolve(false);
    };
    const go = () => {
      signal?.removeEventListener("abort", onAbort);
      running++;
      resolve(true);
    };
    waiters.push(go);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}
function release() {
  running--;
  waiters.shift()?.();
}

function workerCommand(): { cmd: string; args: string[] } {
  const js = path.join(here, "diarize-worker.js");
  if (existsSync(js)) return { cmd: process.execPath, args: [js] };
  // Running from source (tests, `tsx watch`): the TypeScript file through tsx.
  return { cmd: process.execPath, args: ["--import", "tsx", path.join(here, "diarize-worker.ts")] };
}

function runWorker(audioPath: string, speakerCount: number | null, signal?: AbortSignal): Promise<DiarizeResult & { audioSeconds: number }> {
  return new Promise((resolve, reject) => {
    const { cmd, args } = workerCommand();
    const child: ChildProcess = spawn(cmd, [...args, audioPath, modelsDir(), String(maxSeconds()), process.env.DIARIZE_EMBED_MAX_SECONDS || "600", String(speakerCount ?? 0)], {
      stdio: ["ignore", "pipe", "pipe"],
    });
    const out: Buffer[] = [];
    let err = "";
    let aborted = false;
    const onAbort = () => {
      aborted = true;
      child.kill("SIGKILL");
    };
    if (signal?.aborted) onAbort();
    else signal?.addEventListener("abort", onAbort, { once: true });
    child.stdout!.on("data", (d: Buffer) => out.push(d));
    child.stderr!.on("data", (d: Buffer) => (err = (err + d.toString()).slice(-600)));
    child.on("error", reject);
    child.on("close", (code, sig) => {
      signal?.removeEventListener("abort", onAbort);
      if (aborted) return reject(new Error("aborted"));
      if (code !== 0) return reject(new Error(`worker ${sig ?? code}: ${err.trim()}`));
      try {
        resolve(JSON.parse(Buffer.concat(out).toString()));
      } catch (e) {
        reject(e);
      }
    });
  });
}

/**
 * Runs speaker diarization over the whole audio file. Returns null when it is off, unavailable,
 * the audio is longer than DIARIZE_MAX_SECONDS, cancelled or failed (logged as `diarize_failed`):
 * the job then succeeds without speakers. Aborting `signal` kills the worker promptly.
 */
export async function diarize(audioPath: string, opts: { durationSeconds: number; speakerCount?: number | null; signal?: AbortSignal }): Promise<DiarizeResult | null> {
  if (!enabled()) return null;
  if (!modelsPresent()) {
    if (!warnedMissing) {
      warnedMissing = true;
      log("warn", "diarize_unavailable", { reason: "models_missing", dir: modelsDir(), hint: "run `pnpm fetch-models` (the Docker image does this at build time)" });
    }
    return null;
  }
  if (opts.durationSeconds > maxSeconds()) {
    log("warn", "diarize_skipped", { reason: "too_long", seconds: Math.round(opts.durationSeconds), max: maxSeconds() });
    return null;
  }
  if (opts.signal?.aborted) return null;
  if (!(await acquire(opts.signal))) return null;
  const started = process.hrtime.bigint();
  try {
    if (opts.signal?.aborted) return null;
    const r = await runWorker(audioPath, opts.speakerCount ?? null, opts.signal);
    const seconds = Number(process.hrtime.bigint() - started) / 1e9;
    diarizeSeconds.observe(seconds);
    log("info", "diarize_done", { speakers: r.speakers.length, audioSeconds: Math.round(r.audioSeconds), seconds: Math.round(seconds * 10) / 10 });
    return { turns: r.turns, speakers: r.speakers };
  } catch (e) {
    if (opts.signal?.aborted) return null;
    log("warn", "diarize_failed", { error: (e as Error).message.slice(0, 400) });
    return null;
  } finally {
    release();
  }
}

/** Gives every line the speaker with the largest time overlap; lines with no overlap keep `speaker: null`. */
export function assignSpeakers(lines: ResultLine[], turns: SpeakerTurn[]): ResultLine[] {
  return lines.map((l) => {
    const overlap = new Map<string, number>();
    for (const t of turns) {
      // A zero-length line (a timestamp only) takes the turn that contains its start.
      const o = l.end > l.start ? Math.min(l.end, t.end) - Math.max(l.start, t.start) : l.start >= t.start && l.start < t.end ? 1 : 0;
      if (o > 0) overlap.set(t.speaker, (overlap.get(t.speaker) ?? 0) + o);
    }
    let best: string | null = null;
    let bestO = 0;
    for (const [s, o] of overlap) {
      if (o > bestO) {
        bestO = o;
        best = s;
      }
    }
    return { ...l, speaker: best };
  });
}

export { EMBEDDING_MODEL_NAME };
