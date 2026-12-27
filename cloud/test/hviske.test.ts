import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { execFileSync } from "node:child_process";
import { chmod, copyFile, mkdir, mkdtemp, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { HviskeWorkerPool, createDanishEngine, hviskeFenceAllows, parseAllowList, type DanishEngine } from "../src/hviske.js";
import { OpenRouter } from "../src/openrouter.js";
import { purgeExpired } from "../src/retention.js";
import { countWords } from "../src/usage.js";
import { requestCancel, runJob } from "../src/worker.js";

// LICENCE: design partners only. The feature under test is dormant and fenced (src/hviske.ts). Every engine here is a fake; no weights are involved.
process.env.DIARIZE_ENABLED = "0";

let pg: EmbeddedPostgres, pool: Pool, dir: string, wav: string;
const calls: Array<{ host: string; model: string; language: string | null }> = [];
let detected = "danish";
let down = false;

const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
  const u = new URL(String(url));
  if (u.pathname.endsWith("/chat/completions")) {
    const sent = JSON.parse(String(init!.body)) as { model: string };
    calls.push({ host: "chat", model: sent.model, language: null });
    return Response.json({ choices: [{ message: { content: JSON.stringify({ summary: "S", decisions: [], actions: [] }) } }] });
  }
  const form = init!.body as FormData;
  calls.push({ host: u.host, model: String(form.get("model")), language: (form.get("language") as string) ?? null });
  if (u.host === "asr.test") return Response.json({ text: "hej verden i dag" }); // the existing self-hosted, text-only route
  return Response.json({ language: detected, segments: [{ start: 0, end: 5, text: "provider heard this" }], usage: { cost: 0.01 } });
}) as typeof fetch;

/** An engine that returns the same Danish text for every chunk, or does what the test says. */
class FakeEngine implements DanishEngine {
  readonly model = "hviske-v5-tiny";
  calls = 0;
  failOn = (_n: number): boolean => false;
  block = false;
  aborted = false;
  async transcribe(_file: string, signal?: AbortSignal) {
    const n = ++this.calls;
    if (this.block) {
      await new Promise<void>((_, reject) =>
        signal?.addEventListener("abort", () => {
          this.aborted = true;
          reject(signal.reason);
        }),
      );
    }
    if (this.failOn(n)) throw new Error("worker down");
    return { text: "hej verden i dag" };
  }
  async close() {}
}

const base = {
  DATABASE_URL: "postgres://t:t@localhost:54420/t",
  OPENROUTER_API_KEY: "x",
  API_KEYS: "skjald:k",
  CHUNK_SECONDS: "30",
  CHUNK_OVERLAP_SECONDS: "2",
};
let account: { id: string; email: string };
let other: { id: string; email: string };
const cfgOf = (extra: Record<string, string> = {}): Config => loadConfig({ ...base, DATA_DIR: path.join(dir, "data"), ...extra });
const enabled = () => cfgOf({ HVISKE_CLOUD_ENABLED: "1", HVISKE_CLOUD_ALLOWED_ACCOUNTS: account.id, HVISKE_WEIGHTS_DIR: "/mounted/weights" });

async function newAccount(email: string) {
  const r = await pool.query<{ id: string }>("INSERT INTO accounts (email, apple_sub) VALUES ($1, gen_random_uuid()::text) RETURNING id", [email]);
  return { id: r.rows[0]!.id, email };
}

async function job(cfg: Config, request: object, opts: { accountId?: string | null; engine?: DanishEngine | null; routes?: string } = {}) {
  const id = crypto.randomUUID();
  const audio = path.join(dir, "data", id, "upload");
  await mkdir(path.dirname(audio), { recursive: true });
  await copyFile(wav, audio);
  const accountId = opts.accountId === undefined ? account.id : opts.accountId;
  await pool.query("INSERT INTO jobs (id, app_id, account_id, request, audio_path) VALUES ($1,'skjald',$2,$3,$4)", [id, accountId, JSON.stringify(request), audio]);
  const c = opts.routes ? { ...cfg, TRANSCRIBE_ROUTES: opts.routes } : cfg;
  const or = new OpenRouter(c, fakeFetch, { DA_KEY: "secret" });
  await runJob(pool, or, c, { id, audio_path: audio, request, account_id: accountId }, { danish: opts.engine ?? null });
  return { id, row: (await pool.query("SELECT * FROM jobs WHERE id = $1", [id])).rows[0] as Record<string, any> };
}
const req = (language: string) => ({ language, vocabulary: [], markersMs: [], source: "mac" });
const asr = () => calls.filter((c) => c.host !== "chat");

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-hviske-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54420, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wav]);
  pool = createPool(base.DATABASE_URL);
  await migrate(pool);
  account = await newAccount("partner@example.com");
  other = await newAccount("stranger@example.com");
}, 400_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

describe("the fence (pure)", () => {
  it("is off by default and lists nobody by default", () => {
    const cfg = cfgOf();
    expect(cfg.HVISKE_CLOUD_ENABLED).toBe("0");
    expect(cfg.HVISKE_CLOUD_ALLOWED_ACCOUNTS).toBe("");
    expect(hviskeFenceAllows(cfg, { id: account.id, email: account.email })).toBe(false);
    expect(createDanishEngine(cfg)).toBeNull();
  });
  it("needs the flag, the weights, and a listed id or email; there is no wildcard", () => {
    const on = { HVISKE_CLOUD_ENABLED: "1" as const, HVISKE_WEIGHTS_DIR: "/w" };
    const a = { id: "11111111-1111-1111-1111-111111111111", email: "Partner@Example.com" };
    expect(hviskeFenceAllows({ ...on, HVISKE_CLOUD_ALLOWED_ACCOUNTS: "" }, a)).toBe(false);
    expect(hviskeFenceAllows({ ...on, HVISKE_CLOUD_ALLOWED_ACCOUNTS: "*" }, a)).toBe(false);
    expect(hviskeFenceAllows({ ...on, HVISKE_CLOUD_ALLOWED_ACCOUNTS: " partner@example.com " }, a)).toBe(true);
    expect(hviskeFenceAllows({ ...on, HVISKE_CLOUD_ALLOWED_ACCOUNTS: a.id }, a)).toBe(true);
    expect(hviskeFenceAllows({ ...on, HVISKE_CLOUD_ALLOWED_ACCOUNTS: a.id }, { id: null, email: null })).toBe(false);
    expect(hviskeFenceAllows({ ...on, HVISKE_WEIGHTS_DIR: undefined, HVISKE_CLOUD_ALLOWED_ACCOUNTS: a.id }, a)).toBe(false);
    expect(hviskeFenceAllows({ HVISKE_CLOUD_ENABLED: "0", HVISKE_WEIGHTS_DIR: "/w", HVISKE_CLOUD_ALLOWED_ACCOUNTS: a.id }, a)).toBe(false);
    expect([...parseAllowList(" A@b.c ,, d ")]).toEqual(["a@b.c", "d"]);
  });
  it("starts no engine when the weights are not mounted, or nobody is listed", () => {
    expect(createDanishEngine(cfgOf({ HVISKE_CLOUD_ENABLED: "1", HVISKE_CLOUD_ALLOWED_ACCOUNTS: "a@b.c", HVISKE_WEIGHTS_DIR: "/nonexistent" }))).toBeNull();
    expect(createDanishEngine(cfgOf({ HVISKE_CLOUD_ENABLED: "1", HVISKE_WEIGHTS_DIR: dir }))).toBeNull();
  });
});

describe("routing Danish to hviske", () => {
  it("sends Danish to hviske when enabled and the account is listed; no provider speech-to-text; own host costs nothing", async () => {
    calls.length = 0;
    const eng = new FakeEngine();
    const { row } = await job(enabled(), req("da"), { engine: eng });
    expect(row.status).toBe("done");
    expect(eng.calls).toBe(3); // 70 s at 30 s chunks
    expect(asr()).toHaveLength(0); // OpenRouter's speech-to-text heard nothing
    expect(calls.some((c) => c.host === "chat")).toBe(true); // the outcome step still uses the chat model
    expect(row.transcribed_by).toBe("hviske");
    expect(row.model).toBe("hviske-v5-tiny");
    expect(Number(row.cost_usd)).toBe(0);
    expect(row.transcript.length).toBeGreaterThan(0);
  }, 60_000);

  it("a listed email works too, and auto-detected Danish is routed (the detection clip still goes to the provider)", async () => {
    calls.length = 0;
    detected = "danish";
    const cfg = cfgOf({ HVISKE_CLOUD_ENABLED: "1", HVISKE_CLOUD_ALLOWED_ACCOUNTS: "PARTNER@example.com", HVISKE_WEIGHTS_DIR: "/w" });
    const eng = new FakeEngine();
    const { row } = await job(cfg, req("auto"), { engine: eng });
    expect(row.language).toBe("da");
    expect(row.transcribed_by).toBe("hviske");
    expect(asr()).toHaveLength(1); // exactly the detection clip
  }, 60_000);

  it("flag unset: nothing changes (the engine is never asked, the provider transcribes, no transcribed_by)", async () => {
    calls.length = 0;
    const eng = new FakeEngine();
    const cfg = cfgOf({ HVISKE_CLOUD_ALLOWED_ACCOUNTS: account.id, HVISKE_WEIGHTS_DIR: "/w" });
    const { id, row } = await job(cfg, req("da"), { engine: eng });
    expect(eng.calls).toBe(0);
    expect(row.status).toBe("done");
    expect(row.transcribed_by).toBeNull();
    expect(row.model).toBe(cfg.TRANSCRIBE_MODEL);
    expect(asr().length).toBeGreaterThan(0);
    const res = await createApp(pool, cfg).request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } });
    expect(Object.keys(await res.json())).not.toContain("transcription");
  }, 60_000);

  it("not on the allow list, empty list, or a job with no account: the provider", async () => {
    for (const [cfg, accountId] of [
      [enabled(), other.id],
      [cfgOf({ HVISKE_CLOUD_ENABLED: "1", HVISKE_CLOUD_ALLOWED_ACCOUNTS: "", HVISKE_WEIGHTS_DIR: "/w" }), account.id],
      [enabled(), null],
    ] as const) {
      calls.length = 0;
      const eng = new FakeEngine();
      const { row } = await job(cfg, req("da"), { engine: eng, accountId });
      expect(eng.calls).toBe(0);
      expect(row.transcribed_by).toBeNull();
      expect(asr().length).toBeGreaterThan(0);
    }
  }, 120_000);

  it("other languages keep the existing path", async () => {
    calls.length = 0;
    const eng = new FakeEngine();
    const { row } = await job(enabled(), req("en"), { engine: eng });
    expect(eng.calls).toBe(0);
    expect(row.language).toBe("en");
    expect(row.transcribed_by).toBeNull();
    detected = "swedish";
    calls.length = 0;
    const sv = await job(enabled(), req("auto"), { engine: eng });
    expect(sv.row.language).toBe("sv");
    expect(eng.calls).toBe(0);
  }, 120_000);
});

describe("fallback, cancellation, accounting, purge", () => {
  it("falls back to the provider when hviske errors, records it, and never fails the job", async () => {
    calls.length = 0;
    const eng = new FakeEngine();
    eng.failOn = () => true;
    const { id, row } = await job(enabled(), req("da"), { engine: eng });
    expect(row.status).toBe("done");
    expect(row.transcribed_by).toBe("provider");
    expect(row.model).toBe(enabled().TRANSCRIBE_MODEL);
    expect(eng.calls).toBeLessThanOrEqual(3); // chunks run three at a time; after two failures in one job the engine is left alone
    expect(row.transcript.every((l: any) => l.text === "provider heard this")).toBe(true);
    expect(Number(row.cost_usd)).toBeGreaterThan(0);
    const res = await (await createApp(pool, enabled()).request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } })).json();
    expect(res.transcription).toEqual({ engine: "provider", model: enabled().TRANSCRIBE_MODEL });
  }, 60_000);

  it("a single bad chunk is 'mixed'", async () => {
    const eng = new FakeEngine();
    eng.failOn = (n) => n === 2;
    const { row } = await job(enabled(), req("da"), { engine: eng });
    expect(row.status).toBe("done");
    expect(row.transcribed_by).toBe("mixed");
  }, 60_000);

  it("the result says which engine transcribed", async () => {
    const { id } = await job(enabled(), req("da"), { engine: new FakeEngine() });
    const res = await (await createApp(pool, enabled()).request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } })).json();
    expect(res.transcription).toEqual({ engine: "hviske", model: "hviske-v5-tiny" });
  }, 60_000);

  it("cancelling a running job stops hviske and ends the job cancelled", async () => {
    const eng = new FakeEngine();
    eng.block = true;
    const id = crypto.randomUUID();
    const audio = path.join(dir, "data", id, "upload");
    await mkdir(path.dirname(audio), { recursive: true });
    await copyFile(wav, audio);
    const request = req("da");
    await pool.query("INSERT INTO jobs (id, app_id, account_id, request, audio_path) VALUES ($1,'skjald',$2,$3,$4)", [id, account.id, JSON.stringify(request), audio]);
    const cfg = enabled();
    const running = runJob(pool, new OpenRouter(cfg, fakeFetch), cfg, { id, audio_path: audio, request, account_id: account.id }, { danish: eng });
    for (let i = 0; i < 1200 && eng.calls === 0; i++) await new Promise((r) => setTimeout(r, 50)); // ffmpeg is slow on a loaded machine
    expect(eng.calls).toBeGreaterThan(0);
    expect(requestCancel(id)).toBe(true);
    await running;
    const row = (await pool.query("SELECT status, transcript, audio_path FROM jobs WHERE id = $1", [id])).rows[0];
    expect(eng.aborted).toBe(true);
    expect(row).toMatchObject({ status: "cancelled", transcript: null, audio_path: null });
  }, 60_000);

  it("counts words exactly as the existing path does for the same text", async () => {
    const routes = JSON.stringify({ da: { provider: "openai-compatible", baseUrl: "https://asr.test/v1", model: "x", apiKeyEnv: "DA_KEY", chunkSeconds: 30, overlapSeconds: 2 } });
    const viaRoute = await job(cfgOf(), req("da"), { routes });
    const viaHviske = await job(enabled(), req("da"), { engine: new FakeEngine() });
    expect(asr().some((c) => c.host === "asr.test")).toBe(true);
    const w = (r: Record<string, any>) => countWords(r.transcript, "da");
    expect(w(viaHviske.row)).toBe(w(viaRoute.row));
    expect(viaHviske.row.words).toBe(viaRoute.row.words);
    expect(viaHviske.row.words).toBeGreaterThan(0);
    const usage = await pool.query("SELECT words FROM usage_words WHERE job_id = $1", [viaHviske.id]);
    expect(usage.rows[0].words).toBe(viaHviske.row.words);
  }, 120_000);

  it("the 24 h purge deletes the transcript and keeps the ledger metadata", async () => {
    const { id } = await job(enabled(), req("da"), { engine: new FakeEngine() });
    await pool.query("UPDATE jobs SET expires_at = now() - interval '1 minute' WHERE id = $1", [id]);
    await purgeExpired(pool, enabled());
    const row = (await pool.query("SELECT transcript, outcome, content_purged_at, transcribed_by FROM jobs WHERE id = $1", [id])).rows[0];
    expect(row.transcript).toBeNull();
    expect(row.outcome).toBeNull();
    expect(row.content_purged_at).not.toBeNull();
    expect(row.transcribed_by).toBe("hviske");
  }, 60_000);
});

describe("the worker process protocol", () => {
  async function fakeWorker(body: string): Promise<string> {
    const f = path.join(dir, `fake-worker-${Math.random().toString(36).slice(2)}.mjs`);
    await writeFile(
      f,
      `#!/usr/bin/env node
import readline from "node:readline";
console.log(JSON.stringify({ ready: true }));
readline.createInterface({ input: process.stdin }).on("line", (l) => { const r = JSON.parse(l); ${body} });`,
    );
    await chmod(f, 0o755);
    return f;
  }
  it("answers requests in order over stdin/stdout", async () => {
    const bin = await fakeWorker(`console.log(JSON.stringify({ id: r.id, text: "ok " + r.path }));`);
    const pool2 = new HviskeWorkerPool(bin, dir, 1, 5000);
    expect(await pool2.transcribe("/a.mp3")).toEqual({ text: "ok /a.mp3" });
    expect(await pool2.transcribe("/b.mp3")).toEqual({ text: "ok /b.mp3" });
    await pool2.close();
  });
  it("reports a worker error, a timeout and an abort as failures, and recovers with a fresh process", async () => {
    const bin = await fakeWorker(`if (r.path === "/err") console.log(JSON.stringify({ id: r.id, error: "boom" })); else if (r.path === "/ok") console.log(JSON.stringify({ id: r.id, text: "fine" }));`);
    const p = new HviskeWorkerPool(bin, dir, 1, 400);
    await expect(p.transcribe("/err")).rejects.toThrow("boom");
    await expect(p.transcribe("/hang")).rejects.toThrow("timed out");
    const ctl = new AbortController();
    const aborted = p.transcribe("/hang", ctl.signal);
    setTimeout(() => ctl.abort(new Error("cancelled")), 100);
    await expect(aborted).rejects.toThrow("cancelled");
    expect(await p.transcribe("/ok")).toEqual({ text: "fine" });
    await p.close();
  }, 20_000);
  it("a missing binary is a failure of that call, not a crash", async () => {
    const p = new HviskeWorkerPool("/no/such/hviske-worker", dir, 1, 1000);
    await expect(p.transcribe("/a.mp3")).rejects.toThrow();
    await p.close();
  });
});
