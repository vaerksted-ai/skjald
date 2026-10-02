import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { execFileSync } from "node:child_process";
import { mkdtemp, mkdir, copyFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { loadConfig, type Config } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { runJob } from "../src/worker.js";

let pg: EmbeddedPostgres, pool: Pool, dir: string, wav: string;
const calls: Array<{ host: string; model: string; language: string | null; bytes: number }> = [];
let detected = "danish";
let asrDown = false;

// OpenRouter (default model) hears English-looking segments; the self-hosted "hviske" server is
// text-only, like the real model. Language detection comes back from the default route.
const fakeFetch = (async (url: string | URL | Request, init?: RequestInit) => {
  const u = new URL(String(url));
  if (u.pathname.endsWith("/chat/completions")) {
    const sent = JSON.parse(String(init!.body)) as { model: string };
    calls.push({ host: "chat:" + sent.model, model: sent.model, language: null, bytes: 0 });
    return Response.json({ choices: [{ message: { content: JSON.stringify({ summary: "S", decisions: [], actions: [] }) } }] });
  }
  const form = init!.body as FormData;
  const model = String(form.get("model"));
  calls.push({ host: u.host, model, language: (form.get("language") as string) ?? null, bytes: (form.get("file") as Blob).size });
  if (u.host === "asr.test") {
    if (asrDown) return new Response("bad", { status: 400 });
    return Response.json({ text: "hej verden" });
  }
  return Response.json({ language: detected, segments: [{ start: 0, end: 5, text: "default heard this" }], usage: { cost: 0.01 } });
}) as typeof fetch;

const routes = JSON.stringify({
  da: { provider: "openai-compatible", baseUrl: "https://asr.test/v1", model: "hviske", apiKeyEnv: "DA_KEY", chunkSeconds: 40, overlapSeconds: 0, costPerHourUsd: 0.36, outcomeModel: "da-writer" },
});
let cfg: Config;

async function job(name: string, request: object): Promise<{ id: string; row: Record<string, any> }> {
  const id = crypto.randomUUID();
  const audio = path.join(dir, "data", id, "upload");
  await mkdir(path.dirname(audio), { recursive: true });
  await copyFile(wav, audio);
  await pool.query("INSERT INTO jobs (id, app_id, request, audio_path) VALUES ($1,'skjald',$2,$3)", [id, JSON.stringify(request), audio]);
  await runJob(pool, new OpenRouter(cfg, fakeFetch, { DA_KEY: "secret" }), cfg, { id, audio_path: audio, request });
  return { id, row: (await pool.query("SELECT * FROM jobs WHERE id = $1", [id])).rows[0] };
}

beforeAll(async () => {
  dir = await mkdtemp(path.join(os.tmpdir(), "skjald-cloud-route-"));
  pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54330, persistent: false });
  await pg.initialise();
  await pg.start();
  await pg.createDatabase("t");
  wav = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wav]);
  cfg = loadConfig({ DATABASE_URL: "postgres://t:t@localhost:54330/t", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k", DATA_DIR: path.join(dir, "data"), CHUNK_SECONDS: "30", CHUNK_OVERLAP_SECONDS: "2", TRANSCRIBE_ROUTES: routes });
  pool = createPool(cfg.DATABASE_URL);
  await migrate(pool);
}, 120_000);
afterAll(async () => {
  await pool?.end();
  await pg?.stop();
});

const req = (language: string) => ({ language, vocabulary: [], markersMs: [], source: "mac" });

describe("language routing", () => {
  it("detects Danish, sends it to the Danish route with that route's chunking and outcome model", async () => {
    calls.length = 0;
    detected = "danish";
    const { row } = await job("auto-da", req("auto"));
    expect(row.status).toBe("done");
    expect(row.language).toBe("da");
    expect(row.model).toBe("hviske");
    // 1 detection call on the default route, then 70 s at 40 s per chunk (no overlap) = 2 hviske calls.
    expect(calls.filter((c) => c.host === "asr.test")).toHaveLength(2);
    expect(calls.filter((c) => c.host !== "asr.test" && !c.host.startsWith("chat:")).map((c) => c.language)).toEqual([null]);
    expect(calls.filter((c) => c.host === "asr.test").every((c) => c.language === "da")).toBe(true);
    expect(calls.some((c) => c.host === "chat:da-writer")).toBe(true);
    // Text-only chunks become one line each, placed at their chunk's start.
    expect(row.transcript.map((l: any) => [l.start, l.text])).toEqual([[0, "hej verden"], [40, "hej verden"]]);
    // 0.01 detection + 70 s at $0.36/h from the route's own price.
    expect(Number(row.cost_usd)).toBeCloseTo(0.01 + 0.007, 5);
  }, 60_000);

  it("an explicit language skips detection", async () => {
    calls.length = 0;
    const { row } = await job("explicit", req("da"));
    expect(row.model).toBe("hviske");
    expect(calls.filter((c) => c.host === "openrouter.ai")).toHaveLength(0);
  }, 60_000);

  it("a language with no route uses the default model and its own chunking", async () => {
    calls.length = 0;
    detected = "swedish";
    const { row } = await job("sv", req("auto"));
    expect(row.language).toBe("sv");
    expect(row.model).toBe(cfg.TRANSCRIBE_MODEL);
    expect(calls.filter((c) => c.host === "asr.test")).toHaveLength(0);
  }, 60_000);

  it("falls back to the default model when the specialised server is down", async () => {
    calls.length = 0;
    detected = "danish";
    asrDown = true;
    const { row } = await job("down", req("auto"));
    asrDown = false;
    expect(row.status).toBe("done");
    expect(row.transcript.length).toBeGreaterThan(0);
    expect(row.transcript.every((l: any) => l.text === "default heard this")).toBe(true);
  }, 60_000);
});
