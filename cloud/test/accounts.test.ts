import { afterAll, beforeAll, describe, expect, it, vi } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { serve } from "@hono/node-server";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile } from "node:fs/promises";
import { request as httpRequest } from "node:http";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, MIGRATIONS, type Pool } from "../src/db.js";
import { InvalidTransaction, type AppleVerifier, type VerifiedTransaction } from "../src/entitlements.js";
import { OpenRouter } from "../src/openrouter.js";
import { startWorker } from "../src/worker.js";

const STATIC = "static-key";
let pg: EmbeddedPostgres, pool: Pool, server: ReturnType<typeof serve>, base: string, cfg: Config, wav: string, stopWorker: () => void, dir: string;
let ipCounter = 0;
const logs: string[] = [];

const fakeFetch = (async (url: string | URL | Request) => {
  if (String(url).endsWith("/audio/transcriptions")) return Response.json({ segments: [{ start: 0, end: 5, text: "alpha" }], usage: { cost: 0.01 } });
  return Response.json({ choices: [{ message: { content: JSON.stringify({ summary: "S", decisions: [], actions: [] }) } }], usage: { cost: 0.02 } });
}) as typeof fetch;

// "good:<originalTransactionId>:<days until expiry>[:revoked]". Real verification is NOT exercised here.
const DAY = 86400_000;
const fakeApple: AppleVerifier = {
  async verify(s) {
    const [kind, id, days, flag] = s.split(":");
    if (kind === "good" || kind === "wrongapp" || kind === "wrongproduct") {
      const tx: VerifiedTransaction = {
        originalTransactionId: id!,
        productId: kind === "wrongproduct" ? "other.product" : "cloud.monthly",
        bundleId: kind === "wrongapp" ? "com.other.app" : "skjald.vaerksted.ai",
        environment: "Sandbox",
        expiresAt: new Date(Date.now() + Number(days) * DAY),
        originalPurchaseDate: new Date(Date.now() - 3 * DAY),
        revoked: flag === "revoked",
      };
      return tx;
    }
    throw new InvalidTransaction("bad");
  },
};

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-acct-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54331, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  await pg.createDatabase("legacy");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wav]);
  cfg = loadConfig({
    DATABASE_URL: "postgres://t:t@localhost:54331/t",
    OPENROUTER_API_KEY: "x",
    API_KEYS: `skjald:${STATIC}`,
    DATA_DIR: path.join(dir, "data"),
    CHUNK_SECONDS: "30",
    TRUST_PROXY: "true",
    APPLE_PRODUCT_IDS: "cloud.monthly",
    ESTIMATE_BITRATE_BPS: "1000000000", // estimates ~0 so the worker's real-duration re-check is what the tests reach
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  server = serve({ fetch: createApp(pool, cfg, { apple: fakeApple }).fetch, port: 0 });
  base = `http://localhost:${(server.address() as { port: number }).port}`;
  stopWorker = startWorker(pool, new OpenRouter(cfg, fakeFetch), cfg);
  const orig = console.log;
  vi.spyOn(console, "log").mockImplementation((...a) => (logs.push(a.join(" ")), orig === undefined ? undefined : undefined));
}, 120_000);

afterAll(async () => {
  stopWorker?.();
  server?.close();
  await pool?.end();
  await pg?.stop();
});

/** Runs fn with config overrides (the app and worker read cfg per request), then restores them. */
async function withCfg<T>(o: Partial<Config>, fn: () => Promise<T>): Promise<T> {
  const old = Object.fromEntries(Object.keys(o).map((k) => [k, (cfg as Record<string, unknown>)[k]]));
  Object.assign(cfg, o);
  try {
    return await fn();
  } finally {
    Object.assign(cfg, old);
  }
}

const ip = () => `10.1.${Math.floor(++ipCounter / 250)}.${ipCounter % 250}`;
async function newInstall(platform = "ios") {
  const res = await fetch(`${base}/v1/installs`, { method: "POST", headers: { "content-type": "application/json", "x-forwarded-for": ip() }, body: JSON.stringify({ platform, appVersion: "0.5.0" }) });
  expect(res.status).toBe(201);
  const j = (await res.json()) as { installId: string; token: string };
  return { ...j, h: { Authorization: `Bearer ${j.token}` } };
}
const staticH = { Authorization: `Bearer ${STATIC}` };
async function upload(h: Record<string, string>, meta: unknown = { source: "mac" }) {
  const form = new FormData();
  form.set("metadata", JSON.stringify(meta));
  form.set("audio", new Blob([await readFile(wav)]), "tone.wav");
  return fetch(`${base}/v1/jobs`, { method: "POST", headers: h, body: form });
}
async function finish(h: Record<string, string>, jobId: string) {
  let j: { status: string } = { status: "" };
  for (let i = 0; i < 150 && j.status !== "done" && j.status !== "failed"; i++) {
    await new Promise((r) => setTimeout(r, 200));
    j = (await (await fetch(`${base}/v1/jobs/${jobId}`, { headers: h })).json()) as { status: string };
  }
  return j.status;
}
const me = async (h: Record<string, string>) => (await fetch(`${base}/v1/me`, { headers: h })).json() as Promise<{ plan: string; usage: { audioSeconds: number; limitSeconds: number; periodStart: string | null; periodEnd: string | null }; trial: { secondsLeft: number } | null }>;
const putApple = (h: Record<string, string>, signedTransaction: string) => fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...h, "content-type": "application/json" }, body: JSON.stringify({ signedTransaction }) });

describe("migrations", () => {
  it("records versions and is idempotent", async () => {
    await migrate(pool);
    const { rows } = await pool.query("SELECT version FROM schema_migrations ORDER BY version");
    expect(rows.map((r) => r.version)).toEqual(MIGRATIONS.map((m) => m.version));
  });
  it("upgrades a dev database that predates schema_migrations without losing rows", async () => {
    const legacy = createPool("postgres://t:t@localhost:54331/legacy");
    await legacy.query(MIGRATIONS[0]!.sql); // the old single-blob schema
    await legacy.query("INSERT INTO jobs (id, app_id, request) VALUES ('00000000-0000-4000-8000-0000000000aa','skjald','{}')");
    await migrate(legacy);
    await migrate(legacy);
    expect((await legacy.query("SELECT count(*)::int AS n FROM jobs")).rows[0].n).toBe(1);
    expect((await legacy.query("SELECT count(*)::int AS n FROM schema_migrations")).rows[0].n).toBe(MIGRATIONS.length);
    await legacy.query("SELECT install_id, est_seconds FROM jobs");
    await legacy.end();
  });
});

describe("installs and auth", () => {
  it("issues a 32-byte base64url token and stores only its hash", async () => {
    const i = await newInstall();
    expect(i.token).toMatch(/^[A-Za-z0-9_-]{43}$/);
    const { rows } = await pool.query("SELECT token_hash, platform FROM installs WHERE id = $1", [i.installId]);
    expect(rows[0].token_hash).toMatch(/^[0-9a-f]{64}$/);
    expect(rows[0].token_hash).not.toContain(i.token);
    expect(rows[0].platform).toBe("ios");
    expect((await me(i.h)).plan).toBe("none");
  });

  it("validates the install body", async () => {
    const res = await fetch(`${base}/v1/installs`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ platform: "toaster", appVersion: "1" }) });
    expect(res.status).toBe(400);
  });

  it("rate limits installs per IP with Retry-After", async () => {
    await withCfg({ IP_INSTALLS_PER_DAY: 2 }, async () => {
      const headers = { "content-type": "application/json", "x-forwarded-for": "203.0.113.77" };
      const body = JSON.stringify({ platform: "macos", appVersion: "1" });
      expect((await fetch(`${base}/v1/installs`, { method: "POST", headers, body })).status).toBe(201);
      expect((await fetch(`${base}/v1/installs`, { method: "POST", headers, body })).status).toBe(201);
      const third = await fetch(`${base}/v1/installs`, { method: "POST", headers, body });
      expect(third.status).toBe(429);
      expect(Number(third.headers.get("retry-after"))).toBeGreaterThan(0);
      // another address is unaffected
      expect((await fetch(`${base}/v1/installs`, { method: "POST", headers: { ...headers, "x-forwarded-for": "203.0.113.78" }, body })).status).toBe(201);
    });
    // the stored key is a hash, not the address
    const { rows } = await pool.query("SELECT key FROM rate_events WHERE key LIKE 'ip:%'");
    expect(rows.every((r) => !r.key.includes("203.0.113"))).toBe(true);
  });

  it("rejects missing and unknown tokens, and static keys have no /me", async () => {
    expect((await fetch(`${base}/v1/me`)).status).toBe(401);
    expect((await fetch(`${base}/v1/me`, { headers: { Authorization: "Bearer nope" } })).status).toBe(401);
    expect((await fetch(`${base}/v1/me`, { headers: staticH })).status).toBe(403);
  });

  it("scopes jobs to the install that made them", async () => {
    const a = await newInstall();
    const b = await newInstall();
    const res = await upload(a.h);
    expect(res.status).toBe(202);
    const { jobId } = (await res.json()) as { jobId: string };
    const row = (await pool.query("SELECT app_id, install_id FROM jobs WHERE id = $1", [jobId])).rows[0];
    expect(row).toEqual({ app_id: `install:${a.installId}`, install_id: a.installId });
    expect((await fetch(`${base}/v1/jobs/${jobId}`, { headers: a.h })).status).toBe(200);
    expect((await fetch(`${base}/v1/jobs/${jobId}`, { headers: b.h })).status).toBe(404);
    expect((await fetch(`${base}/v1/jobs/${jobId}`, { headers: staticH })).status).toBe(404);
    await finish(a.h, jobId);
  }, 60_000);

  it("a static key still works end to end with no quota", async () => {
    const res = await upload(staticH);
    expect(res.status).toBe(202);
    const { jobId } = (await res.json()) as { jobId: string };
    expect(await finish(staticH, jobId)).toBe("done");
    expect((await pool.query("SELECT install_id FROM jobs WHERE id = $1", [jobId])).rows[0].install_id).toBeNull();
    expect((await pool.query("SELECT count(*)::int AS n FROM usage WHERE job_id = $1", [jobId])).rows[0].n).toBe(0);
  }, 60_000);
});

describe("entitlements", () => {
  it("binds a transaction, reports the plan and expiry", async () => {
    const i = await newInstall();
    const res = await putApple(i.h, "good:orig-1:30");
    expect(res.status).toBe(200);
    const j = (await res.json()) as { plan: string; expiresAt: string };
    expect(j.plan).toBe("cloud");
    expect(new Date(j.expiresAt).getTime()).toBeGreaterThan(Date.now() + 29 * DAY);
    const m = await me(i.h);
    expect(m.plan).toBe("cloud");
    expect(m.trial).toBeNull();
    expect(m.usage.limitSeconds).toBe(cfg.PLAN_SECONDS_PER_PERIOD);
    expect(m.usage.periodStart).not.toBeNull();
    // only a hash of the transaction id is stored
    const { rows } = await pool.query("SELECT original_tx_hash FROM entitlements WHERE install_id = $1", [i.installId]);
    expect(rows[0].original_tx_hash).toMatch(/^[0-9a-f]{64}$/);
    // the same install can refresh it
    expect((await putApple(i.h, "good:orig-1:60")).status).toBe(200);
  });

  it("409 when the subscription is bound to another install", async () => {
    const a = await newInstall();
    const b = await newInstall();
    expect((await putApple(a.h, "good:orig-shared:30")).status).toBe(200);
    expect((await putApple(b.h, "good:orig-shared:30")).status).toBe(409);
    expect((await me(b.h)).plan).toBe("none");
  });

  it("422 for invalid, other-app and other-product transactions", async () => {
    const i = await newInstall();
    expect((await putApple(i.h, "garbage-garbage")).status).toBe(422);
    expect((await putApple(i.h, "wrongapp:x:30")).status).toBe(422);
    expect((await putApple(i.h, "wrongproduct:x:30")).status).toBe(422);
    expect((await fetch(`${base}/v1/entitlements/apple`, { method: "PUT", headers: { ...i.h, "content-type": "application/json" }, body: "{}" })).status).toBe(400);
  });

  it("an expired or revoked transaction gives plan none", async () => {
    const i = await newInstall();
    const expired = (await (await putApple(i.h, "good:orig-exp:-2")).json()) as { plan: string; expiresAt: string };
    expect(expired.plan).toBe("none");
    expect((await me(i.h)).plan).toBe("none");
    const j = await newInstall();
    expect(((await (await putApple(j.h, "good:orig-rev:30:revoked")).json()) as { plan: string }).plan).toBe("none");
  });

  it("503 when the server has no verifier; static keys are refused", async () => {
    const i = await newInstall();
    const bare = serve({ fetch: createApp(pool, cfg, { apple: null }).fetch, port: 0 });
    const b2 = `http://localhost:${(bare.address() as { port: number }).port}`;
    const res = await fetch(`${b2}/v1/entitlements/apple`, { method: "PUT", headers: { ...i.h, "content-type": "application/json" }, body: JSON.stringify({ signedTransaction: "good:zzz:30" }) });
    expect(res.status).toBe(503);
    bare.close();
    expect((await putApple(staticH, "good:q:30")).status).toBe(403);
  });
});

describe("quota and limits", () => {
  it("trial: counts a finished job, then refuses an over-long one in the worker, failed costs nothing", async () => {
    const i = await newInstall();
    await withCfg({ TRIAL_SECONDS: 100 }, async () => {
      expect((await me(i.h)).trial).toEqual({ secondsLeft: 100 });
      const { jobId } = (await (await upload(i.h)).json()) as { jobId: string };
      expect(await finish(i.h, jobId)).toBe("done");
      const m = await me(i.h);
      expect(m.usage.audioSeconds).toBeCloseTo(70, 0);
      expect(m.trial!.secondsLeft).toBeCloseTo(30, 0);

      // The upload estimate (~0) lets it in; the real 70 s exceeds the 30 s left: failed, quota_exceeded, nothing counted.
      const second = (await (await upload(i.h)).json()) as { jobId: string };
      expect(await finish(i.h, second.jobId)).toBe("failed");
      const row = (await pool.query("SELECT error FROM jobs WHERE id = $1", [second.jobId])).rows[0];
      expect(row.error).toBe("quota_exceeded");
      expect((await me(i.h)).usage.audioSeconds).toBeCloseTo(70, 0);
    });
  }, 90_000);

  it("usage survives the client deleting the job", async () => {
    const i = await newInstall();
    const { jobId } = (await (await upload(i.h)).json()) as { jobId: string };
    expect(await finish(i.h, jobId)).toBe("done");
    expect((await fetch(`${base}/v1/jobs/${jobId}`, { method: "DELETE", headers: i.h })).status).toBe(204);
    expect((await me(i.h)).usage.audioSeconds).toBeCloseTo(70, 0);
  }, 60_000);

  it("402 no_plan once the trial is spent; 402 quota_exceeded when the upload cannot fit", async () => {
    const i = await newInstall();
    await pool.query("INSERT INTO usage (job_id, install_id, audio_seconds, on_trial) VALUES (gen_random_uuid(), $1, $2, true)", [i.installId, cfg.TRIAL_SECONDS]);
    const res = await upload(i.h);
    expect(res.status).toBe(402);
    expect(((await res.json()) as { code: string }).code).toBe("no_plan");

    const j = await newInstall();
    await withCfg({ ESTIMATE_BITRATE_BPS: 32000, TRIAL_SECONDS: 60 }, async () => {
      const r = await upload(j.h); // 70 s wav is ~6 MB: ~1500 s at 32 kbps, far over 60
      expect(r.status).toBe(402);
      expect(((await r.json()) as { code: string }).code).toBe("quota_exceeded");
    });
    expect((await pool.query("SELECT count(*)::int AS n FROM jobs WHERE install_id = $1", [j.installId])).rows[0].n).toBe(0);
  });

  it("plan quota is per period and an expired plan falls back to the trial", async () => {
    const i = await newInstall();
    await putApple(i.h, "good:orig-q:30");
    await withCfg({ PLAN_SECONDS_PER_PERIOD: 100 }, async () => {
      await pool.query("INSERT INTO usage (job_id, install_id, audio_seconds, on_trial) VALUES (gen_random_uuid(), $1, 100, false)", [i.installId]);
      expect((await me(i.h)).usage.audioSeconds).toBe(100);
      const r = await upload(i.h);
      expect(r.status).toBe(402);
      expect(((await r.json()) as { code: string }).code).toBe("quota_exceeded");
      // plan usage from an earlier period does not count
      await pool.query("UPDATE usage SET counted_at = now() - interval '40 days' WHERE install_id = $1", [i.installId]);
      expect((await me(i.h)).usage.audioSeconds).toBe(0);
    });
  });

  it("MAX_AUDIO_SECONDS is enforced on the real duration", async () => {
    const i = await newInstall();
    await withCfg({ MAX_AUDIO_SECONDS: 60 }, async () => {
      const { jobId } = (await (await upload(i.h)).json()) as { jobId: string };
      expect(await finish(i.h, jobId)).toBe("failed");
      expect((await pool.query("SELECT error FROM jobs WHERE id = $1", [jobId])).rows[0].error).toBe("audio_too_long");
    });
    expect((await me(i.h)).usage.audioSeconds).toBe(0);
  }, 60_000);

  it("429 with Retry-After past INSTALL_JOBS_PER_HOUR", async () => {
    const i = await newInstall();
    await pool.query("INSERT INTO rate_events (key, at) VALUES ($1, now() - interval '10 minutes'), ($1, now())", [`jobs:${i.installId}`]);
    await withCfg({ INSTALL_JOBS_PER_HOUR: 2 }, async () => {
      const r = await upload(i.h);
      expect(r.status).toBe(429);
      const ra = Number(r.headers.get("retry-after"));
      expect(ra).toBeGreaterThan(2900);
      expect(ra).toBeLessThanOrEqual(3000);
    });
  });

  it("413 for an upload over MAX_UPLOAD_BYTES, before reading it", async () => {
    const i = await newInstall();
    await withCfg({ MAX_UPLOAD_BYTES: 1000 }, async () => {
      expect((await upload(i.h)).status).toBe(413);
    });
  });

  it("411 without Content-Length (chunked)", async () => {
    const i = await newInstall();
    const port = new URL(base).port;
    const status = await new Promise<number>((resolve, reject) => {
      const req = httpRequest({ host: "localhost", port, path: "/v1/jobs", method: "POST", headers: { ...i.h, "content-type": "multipart/form-data; boundary=x", "transfer-encoding": "chunked" } }, (res) => {
        res.resume();
        resolve(res.statusCode!);
      });
      req.on("error", reject);
      req.write("--x--\r\n");
      req.end();
    });
    expect(status).toBe(411);
  });

  it("503 capacity once the day's spend reaches DAILY_COST_LIMIT_USD", async () => {
    const i = await newInstall();
    await pool.query("INSERT INTO daily_cost (day, usd) VALUES (now()::date, 0) ON CONFLICT DO NOTHING");
    await pool.query("UPDATE daily_cost SET usd = 5 WHERE day = (now() AT TIME ZONE 'UTC')::date");
    await withCfg({ DAILY_COST_LIMIT_USD: 5 }, async () => {
      const r = await upload(i.h);
      expect(r.status).toBe(503);
      expect(((await r.json()) as { code: string }).code).toBe("capacity");
      expect(Number(r.headers.get("retry-after"))).toBeGreaterThan(0);
    });
    await withCfg({ DAILY_COST_LIMIT_USD: 5000 }, async () => {
      const ok = await upload(i.h);
      expect(ok.status).toBe(202);
      await finish(i.h, ((await ok.json()) as { jobId: string }).jobId);
    });
    await pool.query("UPDATE daily_cost SET usd = 0");
  }, 60_000);

  it("finished jobs add their cost to the daily total", async () => {
    const before = Number((await pool.query("SELECT COALESCE(sum(usd),0) AS s FROM daily_cost")).rows[0].s);
    const { jobId } = (await (await upload(staticH)).json()) as { jobId: string };
    expect(await finish(staticH, jobId)).toBe("done");
    const after = Number((await pool.query("SELECT COALESCE(sum(usd),0) AS s FROM daily_cost")).rows[0].s);
    expect(after - before).toBeCloseTo(0.05, 5);
  }, 60_000);
});

describe("erasure and hardening", () => {
  it("DELETE /v1/installs/me removes the install, jobs, usage and entitlement binding", async () => {
    const i = await newInstall();
    await putApple(i.h, "good:orig-erase:30");
    const { jobId } = (await (await upload(i.h)).json()) as { jobId: string };
    expect(await finish(i.h, jobId)).toBe("done");
    expect((await pool.query("SELECT count(*)::int AS n FROM usage WHERE install_id = $1", [i.installId])).rows[0].n).toBe(1);

    expect((await fetch(`${base}/v1/installs/me`, { method: "DELETE", headers: i.h })).status).toBe(204);
    for (const t of ["installs WHERE id", "usage WHERE install_id", "entitlements WHERE install_id", "jobs WHERE install_id"]) {
      expect((await pool.query(`SELECT count(*)::int AS n FROM ${t} = $1`, [i.installId])).rows[0].n).toBe(0);
    }
    expect((await pool.query("SELECT count(*)::int AS n FROM rate_events WHERE key = $1", [`jobs:${i.installId}`])).rows[0].n).toBe(0);
    expect((await fetch(`${base}/v1/me`, { headers: i.h })).status).toBe(401);
    // the subscription is free to bind elsewhere
    const other = await newInstall();
    expect((await putApple(other.h, "good:orig-erase:30")).status).toBe(200);
    expect((await fetch(`${base}/v1/installs/me`, { method: "DELETE", headers: staticH })).status).toBe(403);
  }, 60_000);

  it("a job that finishes after its install was erased leaves no usage row", async () => {
    const i = await newInstall();
    const { jobId } = (await (await upload(i.h)).json()) as { jobId: string };
    await fetch(`${base}/v1/installs/me`, { method: "DELETE", headers: i.h });
    await new Promise((r) => setTimeout(r, 4000));
    expect((await pool.query("SELECT count(*)::int AS n FROM usage WHERE job_id = $1", [jobId])).rows[0].n).toBe(0);
  }, 30_000);

  it("never logs a token or a signed transaction, and tags requests with an id", async () => {
    const i = await newInstall();
    await putApple(i.h, "good:orig-log:30");
    await fetch(`${base}/v1/me`, { headers: i.h });
    const res = await fetch(`${base}/health`);
    expect(res.headers.get("x-request-id")).toMatch(/^[0-9a-f-]{36}$/);
    const all = logs.join("\n");
    expect(all).toContain('"evt":"req"');
    expect(all).toContain('"rid"');
    expect(all).not.toContain(i.token);
    expect(all).not.toContain("good:orig-log");
    expect(all).not.toContain(STATIC);
  });
});
