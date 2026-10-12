import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import type { Config } from "./config.js";
import type { Pool } from "./db.js";
import { log } from "./log.js";

/**
 * LICENCE: design partners only. The hviske weights are CC BY-NC 4.0; syv.ai cleared them for named design partners.
 * NOT for general subscribers: paying non-partners keep the general provider. Do not widen the allow list beyond partners
 * (or offer this to everyone) without asking syv.ai.
 *
 * Danish transcription with hviske ON OUR OWN HOST instead of the general provider, for those partners only. The allow list
 * reads like the download fence in routes/models.ts (comma separated, trimmed, lower-cased, no wildcard, empty means nobody),
 * with account ids accepted as well as emails. Dormant by default:
 *   - HVISKE_CLOUD_ENABLED must be "1" (default "0" everywhere: compose, env examples, tests);
 *   - and the job's account must be on HVISKE_CLOUD_ALLOWED_ACCOUNTS (account ids or emails; empty means nobody);
 *   - and HVISKE_WEIGHTS_DIR must name a mounted folder with the model files. The service never downloads weights from a
 *     public address and never copies them; they are not in the repository or the image.
 * The model runs in `hviske-worker` (cloud/hviske-worker), a small Rust program on skjald-core's HviskeModel: one
 * implementation of the log-mel frontend and decoder, shared with the apps.
 */

/** The address or id list, comma separated; case does not matter. */
export function parseAllowList(raw: string | undefined): Set<string> {
  return new Set(
    (raw ?? "")
      .split(",")
      .map((e) => e.trim().toLowerCase())
      .filter(Boolean),
  );
}

/** The fence. False for everybody unless the flag is on, the weights are named and the account is listed (by id or email). `*` is NOT a wildcard. */
export function hviskeFenceAllows(cfg: Pick<Config, "HVISKE_CLOUD_ENABLED" | "HVISKE_CLOUD_ALLOWED_ACCOUNTS" | "HVISKE_WEIGHTS_DIR">, account: { id: string | null; email: string | null }): boolean {
  if (cfg.HVISKE_CLOUD_ENABLED !== "1" || !cfg.HVISKE_WEIGHTS_DIR) return false;
  if (!account.id) return false;
  const allowed = parseAllowList(cfg.HVISKE_CLOUD_ALLOWED_ACCOUNTS);
  if (allowed.size === 0) return false;
  return allowed.has(account.id.toLowerCase()) || (!!account.email && allowed.has(account.email.toLowerCase()));
}

/** Looks the account's email up only when the flag is on, so a service with the feature off makes no extra query. */
export async function accountMayUseHviske(pool: Pool, cfg: Config, accountId: string | null): Promise<boolean> {
  if (cfg.HVISKE_CLOUD_ENABLED !== "1" || !accountId) return false;
  const { rows } = await pool.query<{ email: string | null }>("SELECT email FROM accounts WHERE id = $1", [accountId]);
  return hviskeFenceAllows(cfg, { id: accountId, email: rows[0]?.email ?? null });
}

export interface DanishEngine {
  /** Recorded on the job and shown to the person ("hviske-v5-tiny"). */
  readonly model: string;
  /** Transcribes one chunk of audio (a file of about 30 s). Throws on failure; rejects with the signal's reason when aborted. */
  transcribe(file: string, signal?: AbortSignal): Promise<{ text: string }>;
  close(): Promise<void>;
}

interface Pending {
  child: ChildProcessWithoutNullStreams;
  resolve: (r: { text: string }) => void;
  reject: (e: Error) => void;
  timer: NodeJS.Timeout;
}

/** One hviske-worker child: starts on first use, answers one request at a time, is killed and replaced after a timeout, an abort or a crash. */
class WorkerProcess {
  private child: ChildProcessWithoutNullStreams | null = null;
  private ready: Promise<void> | null = null;
  private pending = new Map<number, Pending>();
  private nextId = 1;
  busy = false;

  constructor(private bin: string, private weightsDir: string, private timeoutMs: number) {}

  private start(): Promise<void> {
    const child = spawn(this.bin, [], { env: { ...process.env, HVISKE_WEIGHTS_DIR: this.weightsDir }, stdio: ["pipe", "pipe", "pipe"] });
    this.child = child;
    let buf = "";
    let onReady: (() => void) | null = null;
    const ready = new Promise<void>((resolve, reject) => {
      onReady = resolve;
      child.once("error", (e) => reject(e));
      child.once("exit", (code) => reject(new Error(`hviske-worker exited ${code} before it was ready`)));
    });
    child.stdout.on("data", (d: Buffer) => {
      buf += d.toString("utf8");
      let i: number;
      while ((i = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        try {
          const m = JSON.parse(line) as { ready?: boolean; id?: number; text?: string; error?: string };
          if (m.ready) onReady?.();
          else if (typeof m.id === "number") {
            const p = this.pending.get(m.id);
            if (!p) continue;
            this.pending.delete(m.id);
            clearTimeout(p.timer);
            if (m.error) p.reject(new Error(m.error));
            else p.resolve({ text: m.text ?? "" });
          }
        } catch {
          /* not a protocol line: ignore */
        }
      }
    });
    // stderr is timing and errors only (never transcript text); it goes to the log at debug-level weight.
    child.stderr.on("data", (d: Buffer) => log("info", "hviske_worker_stderr", { line: d.toString("utf8").slice(0, 300).trim() }));
    child.on("exit", (code) => {
      if (this.child === child) {
        this.child = null;
        this.ready = null;
      }
      for (const [id, p] of this.pending) {
        if (p.child !== child) continue; // a request already sent to a newer process
        clearTimeout(p.timer);
        p.reject(new Error(`hviske-worker exited ${code}`));
        this.pending.delete(id);
      }
    });
    return ready;
  }

  kill(): void {
    // Forget the process at once: the next request must start a fresh one, not write to this one while its exit is still on the way.
    const child = this.child;
    this.child = null;
    this.ready = null;
    child?.kill("SIGKILL");
  }

  async transcribe(file: string, signal?: AbortSignal): Promise<{ text: string }> {
    signal?.throwIfAborted();
    this.ready ??= this.start();
    await this.ready;
    signal?.throwIfAborted();
    const child = this.child;
    if (!child) throw new Error("hviske-worker is not running");
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const done = () => signal?.removeEventListener("abort", onAbort);
      const timer = setTimeout(() => {
        this.pending.delete(id);
        done();
        this.kill(); // a stuck model is replaced, not waited for
        reject(new Error("hviske-worker timed out"));
      }, this.timeoutMs);
      const onAbort = () => {
        this.pending.delete(id);
        clearTimeout(timer);
        this.kill(); // the chunk in flight is thrown away; the next request starts a fresh process
        reject(signal!.reason ?? new Error("aborted"));
      };
      signal?.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, {
        child,
        resolve: (r) => (done(), resolve(r)),
        reject: (e) => (done(), reject(e)),
        timer,
      });
      child.stdin.write(JSON.stringify({ id, path: file }) + "\n");
    });
  }
}

/** Runs HVISKE_WORKERS child processes (default 1); requests wait for a free one. */
export class HviskeWorkerPool implements DanishEngine {
  readonly model = "hviske-v5-tiny";
  private workers: WorkerProcess[];
  private waiting: Array<() => void> = [];

  constructor(bin: string, weightsDir: string, size: number, timeoutMs: number) {
    this.workers = Array.from({ length: Math.max(1, size) }, () => new WorkerProcess(bin, weightsDir, timeoutMs));
  }

  private async take(signal?: AbortSignal): Promise<WorkerProcess> {
    for (;;) {
      signal?.throwIfAborted();
      const w = this.workers.find((x) => !x.busy);
      if (w) {
        w.busy = true;
        return w;
      }
      await new Promise<void>((r) => this.waiting.push(r));
    }
  }

  async transcribe(file: string, signal?: AbortSignal): Promise<{ text: string }> {
    const w = await this.take(signal);
    try {
      return await w.transcribe(file, signal);
    } finally {
      w.busy = false;
      this.waiting.shift()?.();
    }
  }

  async close(): Promise<void> {
    for (const w of this.workers) w.kill();
  }
}

/**
 * The engine, or null when the feature is off or cannot run here. Null is not an error: the service goes on with the general
 * provider. Logs the reason once, never a path under the weights folder beyond its name.
 */
export function createDanishEngine(cfg: Config): DanishEngine | null {
  if (cfg.HVISKE_CLOUD_ENABLED !== "1") return null;
  if (!cfg.HVISKE_WEIGHTS_DIR || !existsSync(path.join(cfg.HVISKE_WEIGHTS_DIR, "encoder.onnx"))) {
    log("warn", "hviske_cloud_unavailable", { reason: "HVISKE_WEIGHTS_DIR is unset or has no model" });
    return null;
  }
  if (parseAllowList(cfg.HVISKE_CLOUD_ALLOWED_ACCOUNTS).size === 0) {
    log("warn", "hviske_cloud_nobody_allowed", { note: "HVISKE_CLOUD_ALLOWED_ACCOUNTS is empty: no account uses it" });
    return null;
  }
  log("warn", "hviske_cloud_enabled", { note: "LICENCE: design partners only (CC BY-NC weights cleared by syv.ai for named partners, not general subscribers)", workers: cfg.HVISKE_WORKERS });
  return new HviskeWorkerPool(cfg.HVISKE_WORKER_BIN, cfg.HVISKE_WEIGHTS_DIR, cfg.HVISKE_WORKERS, cfg.HVISKE_CHUNK_TIMEOUT_SECONDS * 1000);
}
