import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { copyFile, mkdir, mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { Hono } from "hono";

// The seams the worker calls. diarize and push are replaced so the worker's wiring can be observed (the real ones have their own tests).
const seams = vi.hoisted(() => ({
  diarize: vi.fn(),
  assignSpeakers: vi.fn((lines: unknown[]) => lines),
  notify: vi.fn(async () => {}),
}));
vi.mock("../src/diarize.js", () => ({ diarize: seams.diarize, assignSpeakers: seams.assignSpeakers }));
vi.mock("../src/push.js", () => ({ notifyJobFinished: seams.notify }));

import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { recoverOwnJobs, startWorker } from "../src/worker.js";
import { failOrphans, purgeExpired, purgeLedger } from "../src/retention.js";
import { clientVersionMiddleware, compareVersions, parseVersion } from "../src/middleware/clientVersion.js";
import { registry } from "../src/metrics.js";

// Port 54403 is this file's: the other test files use their own.
const PORT = 54403;
let pg: EmbeddedPostgres, pool: Pool, dir: string, wav: string;

function conf(extra: Record<string, string> = {}): Config {
  return loadConfig({
    DATABASE_URL: `postgres://t:t@localhost:${PORT}/t`,
    OPENROUTER_API_KEY: "x",
    API_KEYS: "skjald:k",
    DATA_DIR: path.join(dir, "data"),
    CHUNK_SECONDS: "30",
    CHUNK_OVERLAP_SECONDS: "2",
    WORKER_POLL_MS: "40",
    SWEEP_INTERVAL_SECONDS: "3600",
    ...extra,
  });
}

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-runtime-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PORT, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=40", wav]); // 2 chunks at 30 s
  await mkdir(path.join(dir, "data"), { recursive: true });
  pool = createPool(`postgres://t:t@localhost:${PORT}/t`);
  await migrate(pool);
}, 120_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

/** OpenRouter, faked. `hold` makes every transcription wait for release() or for its request to be aborted; `aborted` counts the latter. */
function fake() {
  const st = { inflight: 0, maxInflight: 0, transcribeCalls: 0, chatCalls: 0, aborted: 0, holding: false, released: new Set<() => void>() };
  const release = () => {
    st.holding = false;
    for (const r of st.released) r();
    st.released.clear();
  };
  const fetchImpl = (async (url: string | URL | Request, init?: RequestInit) => {
    const u = String(url);
    if (u.endsWith("/audio/transcriptions")) {
      st.transcribeCalls++;
      st.inflight++;
      st.maxInflight = Math.max(st.maxInflight, st.inflight);
      try {
        if (st.holding) {
          await new Promise<void>((resolve, reject) => {
            st.released.add(resolve);
            init?.signal?.addEventListener(
              "abort",
              () => {
                st.aborted++;
                reject(new DOMException("aborted", "AbortError"));
              },
              { once: true },
            );
          });
        } else await new Promise((r) => setTimeout(r, 30));
      } finally {
        st.inflight--;
      }
      return Response.json({ segments: [{ start: 0, end: 5, text: "alpha beta" }], usage: { cost: 0.01 } });
    }
    st.chatCalls++;
    return Response.json({ choices: [{ message: { content: JSON.stringify({ summary: "Short.", decisions: [], actions: [] }) } }], usage: { cost: 0.02 } });
  }) as typeof fetch;
  return { st, release, hold: () => (st.holding = true), fetchImpl };
}

interface JobOpts {
  id?: string;
  status?: string;
  lockedBy?: string | null;
  heartbeatAgoMs?: number | null;
  request?: Record<string, unknown>;
  appId?: string;
  reserved?: number;
  createdAgoDays?: number;
  expiresInHours?: number | null;
  audio?: boolean;
}
async function addJob(cfg: Config, o: JobOpts = {}): Promise<string> {
  const id = o.id ?? crypto.randomUUID();
  const audioPath = path.join(cfg.DATA_DIR, id, "upload");
  if (o.audio !== false) {
    await mkdir(path.dirname(audioPath), { recursive: true });
    await copyFile(wav, audioPath);
  }
  const request = { language: "en", vocabulary: ["Skjald"], markersMs: [1000], source: "mac", ...o.request };
  await pool.query(
    `INSERT INTO jobs (id, app_id, status, request, audio_path, locked_by, heartbeat_at, reserved_words, created_at, expires_at)
     VALUES ($1,$2,$3,$4,$5,$6, CASE WHEN $7::int IS NULL THEN NULL ELSE now() - make_interval(secs => $7::int / 1000.0) END, $8, now() - make_interval(days => $9), CASE WHEN $10::int IS NULL THEN NULL ELSE now() + make_interval(hours => $10) END)`,
    [id, o.appId ?? "skjald", o.status ?? "queued", JSON.stringify(request), o.audio === false ? null : audioPath, o.lockedBy ?? null, o.heartbeatAgoMs ?? null, o.reserved ?? 0, o.createdAgoDays ?? 0, o.expiresInHours ?? null],
  );
  return id;
}
const row = async (id: string) => (await pool.query("SELECT * FROM jobs WHERE id = $1", [id])).rows[0];
const statusOf = async (id: string) => (await row(id))?.status as string;
async function until<T>(fn: () => Promise<T | false | undefined | null> | T | false | undefined | null, ms = 15000, label = "condition"): Promise<T> {
  const t0 = Date.now();
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() - t0 > ms) throw new Error(`timed out waiting for ${label}`);
    await new Promise((r) => setTimeout(r, 40));
  }
}
const stops: Array<() => Promise<void>> = [];
const run = (cfg: Config, f: ReturnType<typeof fake>, instanceId?: string) => {
  const stop = startWorker(pool, new OpenRouter(cfg, f.fetchImpl, {}), cfg, { instanceId });
  stops.push(() => stop(500));
  return stop;
};

beforeEach(async () => {
  // Each test starts with an empty queue and no stray workers.
  await pool.query("DELETE FROM jobs");
  seams.diarize.mockReset().mockResolvedValue(null);
  seams.assignSpeakers.mockClear();
  seams.notify.mockClear();
});
afterEach(async () => {
  for (const s of stops.splice(0)) await s();
});

describe("concurrency", () => {
  it("runs at most WORKER_CONCURRENCY jobs at once, and the provider cap is shared across jobs", async () => {
    const cfg = conf({ WORKER_CONCURRENCY: "2", OPENROUTER_CONCURRENCY: "2", TRANSCRIBE_CONCURRENCY: "2" });
    const f = fake();
    f.hold();
    const ids = [];
    for (let i = 0; i < 5; i++) ids.push(await addJob(cfg));
    run(cfg, f);
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE status = 'transcribing'")).rows[0].n === 2, 15000, "two running");
    let max = 0;
    for (let i = 0; i < 15; i++) {
      max = Math.max(max, (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE status IN ('transcribing','writing')")).rows[0].n);
      await new Promise((r) => setTimeout(r, 40));
    }
    expect(max).toBe(2); // never above the limit, while three wait their turn
    expect((await pool.query("SELECT count(*)::int AS n FROM jobs WHERE status = 'queued'")).rows[0].n).toBe(3);
    expect(f.st.maxInflight).toBeLessThanOrEqual(2); // 2 jobs x 2 chunks would be 4 without the shared cap
    expect((await registry.getSingleMetricAsString("skjald_jobs_running"))).toMatch(/skjald_jobs_running\{[^}]*\} 2/);
    f.release();
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE status = 'done'")).rows[0].n === 5, 30000, "all done");
    expect(f.st.maxInflight).toBeLessThanOrEqual(2);
  }, 60_000);
});

describe("leases and ownership", () => {
  it("heartbeats a running job every LEASE_SECONDS/3", async () => {
    const cfg = conf({ LEASE_SECONDS: "1" });
    const f = fake();
    f.hold();
    const id = await addJob(cfg);
    run(cfg, f, "hb");
    await until(async () => (await row(id)).heartbeat_at, 10000, "first heartbeat");
    const first = (await row(id)).heartbeat_at as Date;
    const next = await until(async () => {
      const t = (await row(id)).heartbeat_at as Date;
      return t > first ? t : false;
    }, 4000, "a later heartbeat");
    expect(next.getTime() - first.getTime()).toBeGreaterThan(100);
    expect((await row(id)).locked_by).toBe("hb");
    f.release();
  }, 30_000);

  it("a restart requeues only this instance's own jobs; another instance's running job is untouched", async () => {
    const cfg = conf();
    const mine = await addJob(cfg, { status: "transcribing", lockedBy: "inst-A", heartbeatAgoMs: 10 });
    const theirs = await addJob(cfg, { status: "transcribing", lockedBy: "inst-B", heartbeatAgoMs: 10 });
    const writing = await addJob(cfg, { status: "writing", lockedBy: "inst-A", audio: false });
    const before = await row(theirs);
    const r = await recoverOwnJobs(pool, cfg, "inst-A");
    expect(r).toEqual({ requeued: 1, failed: 1 });
    expect(await statusOf(mine)).toBe("queued");
    expect(await statusOf(writing)).toBe("failed");
    const after = await row(theirs);
    expect(after.status).toBe("transcribing");
    expect(after.locked_by).toBe("inst-B");
    expect(after.heartbeat_at).toEqual(before.heartbeat_at);
  });

  it("two worker loops on one database never run a job twice, and each takes only jobs it may hold", async () => {
    const cfg = conf({ WORKER_CONCURRENCY: "2" });
    const f = fake();
    const free = [];
    for (let i = 0; i < 6; i++) free.push(await addJob(cfg)); // no owner: either may take them
    const others = [await addJob(cfg, { lockedBy: "w3" }), await addJob(cfg, { lockedBy: "w3" })]; // audio on a third instance's disk
    run(cfg, f, "w1");
    run(cfg, f, "w2");
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE id = ANY($1::uuid[]) AND status = 'done'", [free])).rows[0].n === 6, 40000, "six done");
    // 6 jobs x 2 chunks, one outcome each: a double run would show up as extra calls.
    expect(f.st.transcribeCalls).toBe(12);
    expect(f.st.chatCalls).toBe(6);
    const owners = new Set((await pool.query("SELECT locked_by FROM jobs WHERE id = ANY($1::uuid[])", [free])).rows.map((r) => r.locked_by));
    expect([...owners].every((o) => o === "w1" || o === "w2")).toBe(true);
    for (const id of others) expect(await statusOf(id)).toBe("queued");
  }, 60_000);

  it("fails a job whose owner has been silent for ORPHAN_FAIL_AFTER_MINUTES with instance_lost, and gives its reservation back", async () => {
    const cfg = conf();
    const lost = await addJob(cfg, { status: "transcribing", lockedBy: "gone", heartbeatAgoMs: 31 * 60_000, reserved: 500 });
    const lostCancelled = await addJob(cfg, { status: "transcribing", lockedBy: "gone", heartbeatAgoMs: 31 * 60_000, reserved: 500 });
    await pool.query("UPDATE jobs SET cancel_requested = true WHERE id = $1", [lostCancelled]);
    const alive = await addJob(cfg, { status: "transcribing", lockedBy: "gone", heartbeatAgoMs: 29 * 60_000, reserved: 500 });
    expect(await failOrphans(pool, cfg)).toBe(2);
    const r = await row(lost);
    expect(r).toMatchObject({ status: "failed", error: "instance_lost", reserved_words: 0, audio_path: null });
    expect(r.finished_at).not.toBeNull();
    expect(await statusOf(lostCancelled)).toBe("cancelled"); // the client had asked: it is not a failure
    expect(await row(alive)).toMatchObject({ status: "transcribing", reserved_words: 500 });
    expect(seams.notify).toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ id: lost }), "failed");
    expect(await registry.getSingleMetricAsString("skjald_job_lease_expired_total")).toMatch(/skjald_job_lease_expired_total\{[^}]*\} [1-9]/);
  });
});

describe("cancel", () => {
  const key = { Authorization: "Bearer k" };
  const del = (app: ReturnType<typeof createApp>, id: string) => app.request(`/v1/jobs/${id}`, { method: "DELETE", headers: key });

  it("cancels a queued job at once: audio gone, status cancelled, reservation released, result 409", async () => {
    const cfg = conf();
    const app = createApp(pool, cfg);
    const id = await addJob(cfg, { reserved: 700 });
    const audio = path.join(cfg.DATA_DIR, id);
    expect(existsSync(audio)).toBe(true);
    expect((await del(app, id)).status).toBe(204);
    expect(await row(id)).toMatchObject({ status: "cancelled", audio_path: null, reserved_words: 0 });
    expect(existsSync(audio)).toBe(false);
    expect(((await (await app.request(`/v1/jobs/${id}`, { headers: key })).json()) as { status: string }).status).toBe("cancelled");
    expect((await app.request(`/v1/jobs/${id}/result`, { headers: key })).status).toBe(409);
    expect(seams.notify).toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ id }), "cancelled");
    expect((await del(app, id)).status).toBe(204); // idempotent
    expect((await del(app, crypto.randomUUID())).status).toBe(404);
    expect((await app.request(`/v1/jobs/${id}`, { method: "DELETE", headers: { Authorization: "Bearer other" } })).status).toBe(401);
  });

  it("cancels a running job: the in-flight provider call and the diarizer are aborted, nothing is counted", async () => {
    const cfg = conf({ WORKER_CONCURRENCY: "1" });
    const app = createApp(pool, cfg);
    const f = fake();
    f.hold();
    let diarizeSignal: AbortSignal | undefined;
    seams.diarize.mockImplementation((_p: string, o: { signal: AbortSignal }) => {
      diarizeSignal = o.signal;
      return new Promise((resolve) => o.signal.addEventListener("abort", () => resolve(null)));
    });
    const id = await addJob(cfg, { reserved: 900 });
    run(cfg, f, "c1");
    await until(() => f.st.inflight > 0, 15000, "a chunk in flight");
    expect(diarizeSignal).toBeDefined();
    expect((await del(app, id)).status).toBe(204);
    await until(async () => (await statusOf(id)) === "cancelled", 10000, "cancelled");
    expect(f.st.aborted).toBeGreaterThanOrEqual(1); // the fake saw the request abort
    expect(diarizeSignal!.aborted).toBe(true);
    const r = await row(id);
    expect(r).toMatchObject({ audio_path: null, reserved_words: 0, transcript: null });
    expect(r.words).toBeNull();
    expect(existsSync(path.join(cfg.DATA_DIR, id))).toBe(false);
    expect((await pool.query("SELECT 1 FROM usage_words WHERE job_id = $1", [id])).rowCount).toBe(0);
    expect(seams.notify).toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ id }), "cancelled");
    // The slot is free again: the next job runs.
    f.release();
    seams.diarize.mockResolvedValue(null);
    const next = await addJob(cfg);
    await until(async () => (await statusOf(next)) === "done", 20000, "next job done");
  }, 60_000);

  it("a cancel recorded by another instance reaches the owner through its heartbeat", async () => {
    const cfg = conf({ LEASE_SECONDS: "1" });
    const f = fake();
    f.hold();
    const id = await addJob(cfg);
    run(cfg, f, "owner");
    await until(() => f.st.inflight > 0, 15000, "a chunk in flight");
    await pool.query("UPDATE jobs SET cancel_requested = true WHERE id = $1", [id]); // what DELETE on another instance does
    await until(async () => (await statusOf(id)) === "cancelled", 10000, "cancelled by heartbeat");
    expect(f.st.aborted).toBeGreaterThanOrEqual(1);
  }, 40_000);
});

describe("retention", () => {
  it("purges content at expires_at and keeps the row as the usage ledger", async () => {
    const cfg = conf();
    const id = await addJob(cfg, { status: "done", expiresInHours: -1, audio: false });
    await pool.query("UPDATE jobs SET transcript = $2, outcome = $3, audio_seconds = 40, words = 12, language = 'en', model = 'm', cost_usd = 0.05, audio_path = $4, finished_at = now() WHERE id = $1", [
      id,
      JSON.stringify([{ start: 0, end: 1, speaker: null, text: "secret words" }]),
      JSON.stringify({ summary: "secret", decisions: [], actions: [] }),
      path.join(cfg.DATA_DIR, id, "upload"),
    ]);
    const hasSpeakers = (await pool.query("SELECT 1 FROM information_schema.columns WHERE table_name = 'jobs' AND column_name = 'speakers'")).rowCount === 1;
    if (hasSpeakers) await pool.query("UPDATE jobs SET speakers = '[{\"id\":\"S1\"}]'::jsonb WHERE id = $1", [id]);
    const fresh = await addJob(cfg, { status: "done", expiresInHours: 5, audio: false });
    await pool.query("UPDATE jobs SET transcript = '[]'::jsonb WHERE id = $1", [fresh]);

    expect(await purgeExpired(pool, cfg)).toBe(1);
    const r = await row(id);
    expect(r).toMatchObject({ status: "done", transcript: null, outcome: null, audio_path: null, audio_seconds: 40, words: 12, language: "en", model: "m" });
    expect(Number(r.cost_usd)).toBeCloseTo(0.05);
    expect(r.content_purged_at).not.toBeNull();
    if (hasSpeakers) expect(r.speakers).toBeNull();
    expect(r.request).toEqual({ language: "en", source: "mac" }); // vocabulary and markers are content too
    expect(await row(fresh)).toMatchObject({ content_purged_at: null }); // not expired: untouched
    expect(await purgeExpired(pool, cfg)).toBe(0); // idempotent

    const app = createApp(pool, cfg);
    expect((await app.request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } })).status).toBe(410);
  });

  it("DELETE on a done job purges its content and keeps the ledger row", async () => {
    const cfg = conf();
    const app = createApp(pool, cfg);
    const id = await addJob(cfg, { status: "done", expiresInHours: 20, audio: false });
    await pool.query("UPDATE jobs SET transcript = '[{\"start\":0,\"end\":1,\"speaker\":null,\"text\":\"x\"}]'::jsonb, outcome = '{\"summary\":\"s\",\"decisions\":[],\"actions\":[]}'::jsonb, words = 1 WHERE id = $1", [id]);
    expect((await app.request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } })).status).toBe(200);
    expect((await app.request(`/v1/jobs/${id}`, { method: "DELETE", headers: { Authorization: "Bearer k" } })).status).toBe(204);
    expect(await row(id)).toMatchObject({ status: "done", transcript: null, outcome: null, words: 1 });
    expect((await app.request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } })).status).toBe(410);
  });

  it("deletes ledger rows after LEDGER_RETENTION_MONTHS, and only finished ones", async () => {
    const cfg = conf({ LEDGER_RETENTION_MONTHS: "13" });
    const old = await addJob(cfg, { status: "done", createdAgoDays: 14 * 31, audio: false });
    const recent = await addJob(cfg, { status: "done", createdAgoDays: 12 * 30, audio: false });
    const oldRunning = await addJob(cfg, { status: "transcribing", lockedBy: "x", heartbeatAgoMs: 1, createdAgoDays: 14 * 31, audio: false });
    expect(await purgeLedger(pool, cfg)).toBe(1);
    expect(await row(old)).toBeUndefined();
    expect(await row(recent)).toBeDefined();
    expect(await row(oldRunning)).toBeDefined();
  });
});

describe("seams in the worker", () => {
  it("diarizes in parallel, assigns speakers, counts words, and notifies once", async () => {
    const cfg = conf();
    const f = fake();
    seams.diarize.mockResolvedValue({ turns: [{ start: 0, end: 40, speaker: "S1" }], speakers: [{ id: "S1", seconds: 40, embedding: [1, 0], embeddingModel: "nemo_en_titanet_small" }] });
    seams.assignSpeakers.mockImplementation((lines: Array<Record<string, unknown>>) => lines.map((l) => ({ ...l, speaker: "S1" })));
    const id = await addJob(cfg);
    run(cfg, f);
    await until(async () => (await statusOf(id)) === "done", 30000, "done");
    expect(seams.diarize).toHaveBeenCalledTimes(1);
    expect(seams.diarize.mock.calls[0]![1]).toMatchObject({ durationSeconds: expect.closeTo(40, 0) });
    const r = await row(id);
    expect((r.transcript as Array<{ speaker: string }>).every((l) => l.speaker === "S1")).toBe(true);
    if ("speakers" in r) expect(r.speakers).toEqual([expect.objectContaining({ id: "S1" })]);
    expect(r.words).toBeGreaterThan(0);
    expect(r.finished_at).not.toBeNull();
    await until(() => seams.notify.mock.calls.length > 0, 3000, "notify");
    expect(seams.notify).toHaveBeenCalledTimes(1);
    expect(seams.notify).toHaveBeenCalledWith(expect.anything(), { id, accountId: null }, "done");
  }, 40_000);

  it("skips diarization when the request says diarize:false, and a diarizer failure never fails the job", async () => {
    const cfg = conf();
    const f = fake();
    const off = await addJob(cfg, { request: { diarize: false } });
    run(cfg, f);
    await until(async () => (await statusOf(off)) === "done", 30000, "done");
    expect(seams.diarize).not.toHaveBeenCalled();
    seams.diarize.mockRejectedValue(new Error("onnx exploded"));
    const bad = await addJob(cfg);
    await until(async () => (await statusOf(bad)) === "done", 30000, "done despite diarizer");
    expect((await row(bad)).error).toBeNull();
  }, 70_000);

  it("a failed job releases its reservation and notifies", async () => {
    const cfg = conf();
    const f = { ...fake() };
    const failing = (async () => new Response("nope", { status: 400 })) as unknown as typeof fetch;
    const stop = startWorker(pool, new OpenRouter(cfg, failing, {}), cfg, { instanceId: "fail" });
    stops.push(() => stop(500));
    const id = await addJob(cfg, { reserved: 321 });
    await until(async () => (await statusOf(id)) === "failed", 20000, "failed");
    expect(await row(id)).toMatchObject({ reserved_words: 0, audio_path: null });
    expect(seams.notify).toHaveBeenCalledWith(expect.anything(), expect.objectContaining({ id }), "failed");
    void f;
  }, 40_000);
});

describe("graceful shutdown with several jobs", () => {
  it("jobs that finish inside the grace period are done; jobs that do not go back to the queue with their audio", async () => {
    const cfg = conf({ WORKER_CONCURRENCY: "3" });
    const f = fake();
    f.hold();
    const ids = [await addJob(cfg), await addJob(cfg), await addJob(cfg)];
    const stop = startWorker(pool, new OpenRouter(cfg, f.fetchImpl, {}), cfg, { instanceId: "s1" });
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE status = 'transcribing'")).rows[0].n === 3, 15000, "three running");
    setTimeout(() => f.release(), 150);
    await stop(20000); // plenty: all three finish
    for (const id of ids) expect(await statusOf(id)).toBe("done");

    f.hold();
    const more = [await addJob(cfg), await addJob(cfg)];
    const stop2 = startWorker(pool, new OpenRouter(cfg, f.fetchImpl, {}), cfg, { instanceId: "s1" });
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE id = ANY($1::uuid[]) AND status = 'transcribing'", [more])).rows[0].n === 2, 15000, "two running");
    const t0 = Date.now();
    await stop2(300); // never answers: out of time
    expect(Date.now() - t0).toBeLessThan(6000);
    for (const id of more) {
      const r = await row(id);
      expect(r.status).toBe("queued");
      expect(existsSync(r.audio_path)).toBe(true);
    }
    // The next start of the same instance picks them up.
    f.release();
    const stop3 = startWorker(pool, new OpenRouter(cfg, f.fetchImpl, {}), cfg, { instanceId: "s1" });
    await until(async () => (await pool.query("SELECT count(*)::int AS n FROM jobs WHERE id = ANY($1::uuid[]) AND status = 'done'", [more])).rows[0].n === 2, 30000, "resumed");
    await stop3(1000);
  }, 90_000);
});

describe("client version middleware", () => {
  const build = (min: string, req = "0") => {
    const app = new Hono();
    app.use("*", clientVersionMiddleware({ MIN_CLIENT_VERSIONS: min, REQUIRE_CLIENT_HEADER: req as "0" | "1" }));
    app.get("/health", (c) => c.json({ ok: true }));
    app.get("/ready", (c) => c.json({ ok: true }));
    app.post("/v1/apple/notifications", (c) => c.json({ ok: true }));
    app.get("/v1/me", (c) => c.json({ ok: true }));
    return app;
  };
  const get = (app: Hono, client?: string, p = "/v1/me", method = "GET") => app.request(p, { method, headers: client ? { "X-Skjald-Client": client } : {} });
  const MIN = '{"ios":"0.4.2","macos":"1.0.0"}';

  it("compares numerically, not as strings", () => {
    expect(parseVersion("0.10.0")).toEqual([0, 10, 0]);
    expect(compareVersions([0, 10, 0], [0, 9, 0])).toBe(1);
    expect(compareVersions([1, 2], [1, 2, 0])).toBe(0);
    expect(compareVersions([0, 4, 1], [0, 4, 2])).toBe(-1);
    expect(parseVersion("0.5.0-beta.2")).toEqual([0, 5, 0]);
    expect(parseVersion("beta")).toBeNull();
  });

  it("426 upgrade_required below the platform minimum, with the minimum and the platform in the body", async () => {
    const res = await get(build(MIN), "ios/0.4.1");
    expect(res.status).toBe(426);
    expect(await res.json()).toMatchObject({ code: "upgrade_required", minVersion: "0.4.2", platform: "ios", error: expect.any(String) });
    expect(res.headers.get("X-Skjald-Api")).toBe("3");
  });

  it("accepts the minimum and anything above it, per platform", async () => {
    const app = build(MIN);
    for (const c of ["ios/0.4.2", "ios/0.4.10", "ios/1.0.0", "macos/1.0.0", "macos/2.0.0"]) expect((await get(app, c)).status, c).toBe(200);
    expect((await get(app, "macos/0.9.9")).status).toBe(426);
    expect((await get(app, "ios/0.4.2")).headers.get("X-Skjald-Api")).toBe("3");
  });

  it("a platform with no minimum, an unknown platform and an unparsable version are accepted", async () => {
    const app = build('{"ios":"0.4.2"}');
    expect((await get(app, "macos/0.0.1")).status).toBe(200);
    expect((await get(app, "toaster/0.0.1")).status).toBe(200);
    expect((await get(app, "ios/garbage")).status).toBe(200);
    expect((await get(app, "ios")).status).toBe(200);
  });

  it("a missing header is accepted unless REQUIRE_CLIENT_HEADER=1", async () => {
    expect((await get(build(MIN))).status).toBe(200);
    const strict = await get(build(MIN, "1"));
    expect(strict.status).toBe(426);
    expect(strict.headers.get("X-Skjald-Api")).toBe("3");
    expect((await get(build(MIN, "1"), "ios/0.4.2")).status).toBe(200);
  });

  it("/health, /ready and /v1/apple/notifications are exempt, and still carry X-Skjald-Api", async () => {
    const app = build(MIN, "1");
    for (const [p, m] of [["/health", "GET"], ["/ready", "GET"], ["/v1/apple/notifications", "POST"]] as const) {
      const res = await get(app, "ios/0.0.1", p, m);
      expect(res.status, p).toBe(200);
      expect(res.headers.get("X-Skjald-Api")).toBe("3");
    }
  });

  it("rejects a malformed MIN_CLIENT_VERSIONS at startup", () => {
    expect(() => build("{nope")).toThrow(/MIN_CLIENT_VERSIONS/);
    expect(() => build('{"ios":"x"}')).toThrow(/not a version/);
  });

  it("is wired into the app before auth: a stale client is told to upgrade even without a token, and every response has the header", async () => {
    const app = createApp(pool, conf({ MIN_CLIENT_VERSIONS: MIN }));
    const old = await app.request("/v1/jobs/x", { headers: { "X-Skjald-Client": "ios/0.1.0" } });
    expect(old.status).toBe(426);
    const noAuth = await app.request("/v1/jobs/x", { headers: { "X-Skjald-Client": "ios/0.4.2" } });
    expect(noAuth.status).toBe(401);
    expect(noAuth.headers.get("X-Skjald-Api")).toBe("3");
    const health = await app.request("/health", { headers: { "X-Skjald-Client": "ios/0.1.0" } });
    expect(health.status).toBe(200);
    expect(health.headers.get("X-Skjald-Api")).toBe("3");
  });
});
