import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, copyFile } from "node:fs/promises";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { readdirSync, readFileSync } from "node:fs";
import { Hono } from "hono";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { startWorker } from "../src/worker.js";
import { logLine } from "../src/log.js";
import { httpMetrics, recordJob, recordUpstream, registry, startMetricsServer } from "../src/metrics.js";
import { checkReady, setDraining } from "../src/ready.js";

let pg: EmbeddedPostgres, pool: Pool, dir: string, wav: string, cfg: Config;

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-ops-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54377, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=40", wav]);
  cfg = loadConfig({ DATABASE_URL: "postgres://t:t@localhost:54377/t", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k", DATA_DIR: path.join(dir, "data"), CHUNK_SECONDS: "30" });
  await mkdir(cfg.DATA_DIR, { recursive: true });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
}, 120_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

const get = (port: number, p: string) =>
  new Promise<{ status: number; body: string }>((resolve, reject) => {
    http.get({ host: "127.0.0.1", port, path: p }, (res) => {
      let body = "";
      res.on("data", (d) => (body += d));
      res.on("end", () => resolve({ status: res.statusCode ?? 0, body }));
    }).on("error", reject);
  });

describe("log shape", () => {
  it("is one JSON object with time, level, svc and evt first", () => {
    const o = JSON.parse(logLine("warn", "route_fallback", { id: "x", route: "da" }));
    expect(Object.keys(o).slice(0, 4)).toEqual(["time", "level", "svc", "evt"]);
    expect(o).toMatchObject({ level: "warn", svc: "skjald-cloud", evt: "route_fallback", id: "x" });
    expect(new Date(o.time).toISOString()).toBe(o.time);
  });
});

describe("metrics", () => {
  it("serves the series the alerts select on, on its own listener only", async () => {
    recordJob({ status: "done", model: "m1", language: "da", audioSeconds: 60, costUsd: 0.5 });
    recordJob({ status: "failed", model: null, language: null, costUsd: 0.1 });
    recordUpstream("openrouter.ai", "transcribe", 502, 1.2);
    recordUpstream("openrouter.ai", "chat", "timeout", 90);
    const app = new Hono();
    app.use("*", httpMetrics);
    app.get("/v1/jobs/:id", (c) => c.json({ ok: true }));
    await app.request("/v1/jobs/3b0f6f0e-0000-4000-8000-000000000001");
    await app.request("/nope");

    const server = startMetricsServer({ port: 0, pool, dataDir: cfg.DATA_DIR, dailyCostLimitUsd: 42 });
    await new Promise((r) => server.once("listening", r));
    const addr = server.address() as { address: string; port: number };
    expect(addr.address).toBe("127.0.0.1");
    const res = await get(addr.port, "/metrics");
    expect(res.status).toBe(200);
    for (const needle of [
      'skjald_jobs_total{status="done",model="m1",language="da",service="skjald-cloud"} 1',
      'skjald_jobs_total{status="failed",model="unknown",language="unknown",service="skjald-cloud"} 1',
      "skjald_audio_seconds_total",
      "skjald_cost_usd_total",
      'skjald_upstream_requests_total{upstream="openrouter.ai",op="transcribe",status="502",service="skjald-cloud"} 1',
      'status="timeout"',
      'route="/v1/jobs/:id"', // the pattern, never the id
      'route="unmatched"',
      'skjald_jobs_by_status{status="queued",service="skjald-cloud"} 0',
      "skjald_oldest_queued_age_seconds",
      "skjald_daily_cost_limit_usd{service=\"skjald-cloud\"} 42",
      "skjald_data_dir_free_bytes",
      "skjald_worker_last_poll_timestamp_seconds",
    ]) expect(res.body, needle).toContain(needle);
    expect(res.body).not.toContain("3b0f6f0e");
    expect((await get(addr.port, "/other")).status).toBe(404);
    server.close();
  });
});

describe("launch counts", () => {
  // Reads the gauges registered by the server started in the test above (one registry per process). Values are compared as before/after
  // deltas, so rows other tests leave in the shared database do not matter.
  const read = async (name: string) => {
    const m = await registry.getSingleMetric(name)!.get();
    return Object.fromEntries(m.values.map((v) => [v.labels.store ?? "", v.value]));
  };
  const names = ["skjald_accounts_total", "skjald_accounts_created_7d", "skjald_accounts_active_7d", "skjald_jobs_finished_7d", "skjald_words_7d", "skjald_subscriptions_total", "skjald_subscriptions_created_7d", "skjald_topups_total", "skjald_topups_created_7d"];
  const snapshot = async () => Object.fromEntries(await Promise.all(names.map(async (n) => [n, await read(n)] as const)));

  it("counts accounts, active accounts, finished jobs and words, subscriptions by store and top-ups, from the kept tables", async () => {
    const before = await snapshot();
    const [old, a, b] = [crypto.randomUUID(), crypto.randomUUID(), crypto.randomUUID()];
    await pool.query("INSERT INTO accounts (id, email, created_at) VALUES ($1,'count-old@example.test', now() - interval '30 days'), ($2,'count-a@example.test', now() - interval '1 day'), ($3,'count-b@example.test', now())", [old, a, b]);
    // usage_words: account a has two finished jobs this week (100 + 250 words), account old one 30 days ago (999 words, outside the window).
    await pool.query(
      `INSERT INTO usage_words (job_id, account_id, words, on_trial, counted_at) VALUES
         ($1,$3,100,true, now() - interval '2 days'), ($2,$3,250,true, now()), ($4,$5,999,true, now() - interval '30 days')`,
      [crypto.randomUUID(), crypto.randomUUID(), a, crypto.randomUUID(), old],
    );
    const sub = (account: string, provider: "apple" | "stripe", ageDays: number) =>
      pool.query(
        `INSERT INTO subscriptions (account_id, original_transaction_id, product_id, status, original_purchase_date, period_start, period_end, environment, provider, created_at)
         VALUES ($1,$2,'p','active', now(), now(), now() + interval '30 days','production',$3, now() - make_interval(days => $4))`,
        [account, `count-${crypto.randomUUID()}`, provider, ageDays],
      );
    await sub(old, "stripe", 30);
    await sub(a, "stripe", 1);
    await sub(b, "apple", 0);
    const topup = (account: string, ageDays: number) =>
      pool.query("INSERT INTO topups (id, account_id, hours, words, created_at) VALUES ($1,$2,5,45000, now() - make_interval(days => $3))", [`count-${crypto.randomUUID()}`, account, ageDays]);
    await topup(old, 30);
    await topup(a, 2);

    const after = await snapshot();
    const delta = (n: string, store = "") => (after[n]![store] ?? 0) - (before[n]![store] ?? 0);
    expect(delta("skjald_accounts_total")).toBe(3);
    expect(delta("skjald_accounts_created_7d")).toBe(2);
    expect(delta("skjald_accounts_active_7d")).toBe(1);
    expect(delta("skjald_jobs_finished_7d")).toBe(2);
    expect(delta("skjald_words_7d")).toBe(350);
    expect(delta("skjald_subscriptions_total", "stripe")).toBe(2);
    expect(delta("skjald_subscriptions_total", "apple")).toBe(1);
    expect(delta("skjald_subscriptions_created_7d", "stripe")).toBe(1);
    expect(delta("skjald_subscriptions_created_7d", "apple")).toBe(1);
    expect(delta("skjald_topups_total")).toBe(2);
    expect(delta("skjald_topups_created_7d")).toBe(1);
    expect(Object.keys(after["skjald_subscriptions_total"]!).sort()).toEqual(["apple", "stripe"]);

    // Counts only: the exposed text carries no account id or email.
    const text = await registry.metrics();
    for (const leak of [old, a, b, "example.test"]) expect(text).not.toContain(leak);
  });

  it("logs a warning and keeps the last value when a query fails", async () => {
    const before = await snapshot();
    const real = pool.query.bind(pool);
    (pool as { query: unknown }).query = () => Promise.reject(new Error("down"));
    try {
      expect(await snapshot()).toEqual(before);
    } finally {
      (pool as { query: unknown }).query = real;
    }
  });
});

describe("deploy config", () => {
  it("alert rules only select series the service exposes (an alert on a renamed metric would silently match nothing)", async () => {
    const dir = path.join(__dirname, "..", "deploy", "observability", "alerts");
    const exposed = new Set((await registry.metrics()).split("\n").filter((l) => l && !l.startsWith("#")).map((l) => l.split(/[{ ]/)[0]!));
    const named = new Set<string>();
    for (const f of readdirSync(dir).filter((f) => /\.ya?ml$/.test(f))) {
      for (const m of readFileSync(path.join(dir, f), "utf8").matchAll(/\bskjald_[a-z0-9_]+\b/g)) named.add(m[0].replace(/_(bucket|sum|count)$/, ""));
    }
    expect(named.size).toBeGreaterThan(5);
    const base = (n: string) => n.replace(/_(bucket|sum|count)$/, "");
    const missing = [...named].filter((n) => ![...exposed].some((e) => base(e) === n));
    expect(missing).toEqual([]);
  });
});

describe("readiness", () => {
  it("is ready with a database, ffmpeg and a writable DATA_DIR, and says which check failed", async () => {
    expect(await checkReady(pool, cfg.DATA_DIR)).toMatchObject({ ready: true, checks: { database: true, ffmpeg: true, dataDir: true, accepting: true } }); // extra informational fields (diarization) are allowed
    const missing = await checkReady(pool, path.join(dir, "no-such-dir"));
    expect(missing.ready).toBe(false);
    expect(missing.checks.dataDir).toBe(false);
    const broken = await checkReady({ query: () => Promise.reject(new Error("down")) } as unknown as Pool, cfg.DATA_DIR);
    expect(broken.checks.database).toBe(false);
  });
});

describe("graceful stop", () => {
  it("puts a job that outlives the grace period back in the queue, with its audio", async () => {
    const id = crypto.randomUUID();
    const audio = path.join(cfg.DATA_DIR, id, "upload");
    await mkdir(path.dirname(audio), { recursive: true });
    await copyFile(wav, audio);
    const request = { language: "en", vocabulary: [], markersMs: [], source: "mac" };
    await pool.query("INSERT INTO jobs (id, app_id, request, audio_path) VALUES ($1,'skjald',$2,$3)", [id, JSON.stringify(request), audio]);

    let reached!: () => void;
    const upstream = new Promise<void>((r) => (reached = r));
    const hang = (async () => {
      reached();
      return new Promise<Response>(() => {}); // never answers
    }) as unknown as typeof fetch;
    const stop = startWorker(pool, new OpenRouter(cfg, hang, {}), cfg);
    await upstream; // a chunk is being transcribed
    const t0 = Date.now();
    await stop(300);
    expect(Date.now() - t0).toBeLessThan(5000);
    const row = (await pool.query("SELECT status, audio_path FROM jobs WHERE id = $1", [id])).rows[0];
    expect(row).toEqual({ status: "queued", audio_path: audio });
  }, 30_000);

  it("reports not-accepting once draining starts", async () => {
    setDraining();
    const r = await checkReady(pool, cfg.DATA_DIR);
    expect(r.ready).toBe(false);
    expect(r.checks.accepting).toBe(false);
  });
});
