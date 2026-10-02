import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { serve } from "@hono/node-server";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { startWorker } from "../src/worker.js";

process.env.DIARIZE_ENABLED = "0"; // the real diarizer spawns sherpa-onnx; this file is about the job flow (test/diarize.test.ts covers speakers)
const KEY = "test-key";
let pg: EmbeddedPostgres, pool: Pool, server: ReturnType<typeof serve>, base: string, cfg: Config, wavPath: string, stopWorker: (graceMs?: number) => Promise<void>;
const calls: string[] = [];

// OpenRouter, faked: every chunk "hears" one 5 s line; the chat model returns a fixed outcome.
const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
  const u = String(url);
  calls.push(u);
  if (u.endsWith("/audio/transcriptions")) {
    const file = (init!.body as FormData).get("file") as Blob;
    expect(file.size).toBeGreaterThan(1000); // a real mp3 chunk arrived
    return Response.json({ segments: [{ start: 0, end: 5, text: "alpha beta" }], usage: { cost: 0.01 } });
  }
  return Response.json({
    choices: [{ message: { content: JSON.stringify({ summary: "Short.", decisions: [{ t: 0, text: "Go" }], actions: [{ t: 30, text: "Ship", owner: "Anna" }] }) } }],
    usage: { cost: 0.02 },
  });
}) as typeof fetch;

beforeAll(async () => {
  const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-test-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54380, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wavPath = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wavPath]);
  cfg = loadConfig({
    DATABASE_URL: "postgres://t:t@localhost:54380/t",
    OPENROUTER_API_KEY: "x",
    API_KEYS: `skjald:${KEY}`,
    DATA_DIR: path.join(dir, "data"),
    CHUNK_SECONDS: "30",
    CHUNK_OVERLAP_SECONDS: "2",
  });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
  server = serve({ fetch: createApp(pool, cfg).fetch, port: 0 });
  base = `http://localhost:${(server.address() as { port: number }).port}`;
  stopWorker = startWorker(pool, new OpenRouter(cfg, fakeFetch), cfg);
}, 120_000);

afterAll(async () => {
  await stopWorker?.(2000);
  server?.close();
  await pool?.end();
  await pg?.stop();
});

const auth = { Authorization: `Bearer ${KEY}` };
async function upload(meta: unknown) {
  const form = new FormData();
  form.set("metadata", JSON.stringify(meta));
  form.set("audio", new Blob([await readFile(wavPath)]), "tone.wav");
  return fetch(`${base}/v1/jobs`, { method: "POST", headers: auth, body: form });
}

describe("jobs", () => {
  it("rejects a missing or wrong key", async () => {
    expect((await fetch(`${base}/v1/jobs/x`)).status).toBe(401);
    expect((await fetch(`${base}/v1/jobs/x`, { headers: { Authorization: "Bearer nope" } })).status).toBe(401);
  });

  it("rejects bad metadata and leaves nothing behind", async () => {
    const res = await upload({ source: "toaster" });
    expect(res.status).toBe(400);
    expect((await pool.query("SELECT count(*)::int AS n FROM jobs")).rows[0].n).toBe(0);
  });

  it("transcribes in chunks, writes the outcome, deletes the audio, then deletes the job", async () => {
    const res = await upload({ language: "auto", vocabulary: ["Skjald"], markersMs: [], source: "mac" });
    expect(res.status).toBe(202);
    const { jobId } = (await res.json()) as { jobId: string };

    // Result is a 409 until the job is done.
    expect((await fetch(`${base}/v1/jobs/${jobId}/result`, { headers: auth })).status).toBe(409);

    let status = "";
    for (let i = 0; i < 100 && status !== "done" && status !== "failed"; i++) {
      await new Promise((r) => setTimeout(r, 200));
      status = ((await (await fetch(`${base}/v1/jobs/${jobId}`, { headers: auth })).json()) as { status: string }).status;
    }
    expect(status).toBe("done");

    const st = (await (await fetch(`${base}/v1/jobs/${jobId}`, { headers: auth })).json()) as { transcribedUntil: number };
    expect(st.transcribedUntil).toBeCloseTo(70, 0);

    const result = (await (await fetch(`${base}/v1/jobs/${jobId}/result`, { headers: auth })).json()) as {
      transcript: Array<{ start: number; text: string }>;
      outcome: { summary: string; actions: Array<{ owner: string }> };
    };
    // 70 s at 30 s per chunk: chunks start at 0, 30 and 60, and each line is shifted onto the recording's clock.
    expect(result.transcript.map((l) => l.start)).toEqual([0, 30, 60]);
    expect(result.outcome.summary).toBe("Short.");
    expect(result.outcome.actions[0]!.owner).toBe("Anna");

    // Privacy: the uploaded audio is gone as soon as transcription is, before the result is fetched.
    expect(existsSync(path.join(cfg.DATA_DIR, jobId))).toBe(false);
    const row = (await pool.query("SELECT audio_path, cost_usd FROM jobs WHERE id = $1", [jobId])).rows[0];
    expect(row.audio_path).toBeNull();
    expect(Number(row.cost_usd)).toBeCloseTo(0.05, 5); // 3 chunks x 0.01 + outcome 0.02

    expect((await fetch(`${base}/v1/jobs/${jobId}`, { method: "DELETE", headers: auth })).status).toBe(204);
    // Deleting a finished job removes its content and keeps the usage record: the status stays, the result is gone (410).
    expect((await fetch(`${base}/v1/jobs/${jobId}/result`, { headers: auth })).status).toBe(410);
    const kept = (await pool.query("SELECT status, transcript, outcome, content_purged_at FROM jobs WHERE id = $1", [jobId])).rows[0];
    expect(kept.status).toBe("done");
    expect(kept.transcript).toBeNull();
    expect(kept.outcome).toBeNull();
    expect(kept.content_purged_at).not.toBeNull();
    expect((await fetch(`${base}/v1/jobs/${jobId}`, { method: "DELETE", headers: { Authorization: "Bearer nope" } })).status).toBe(401);
  }, 60_000);

  it("does not show one app's job to another key", async () => {
    await pool.query("INSERT INTO jobs (id, app_id, request) VALUES ('00000000-0000-4000-8000-000000000001','other','{}')");
    expect((await fetch(`${base}/v1/jobs/00000000-0000-4000-8000-000000000001`, { headers: auth })).status).toBe(404);
  });
});
