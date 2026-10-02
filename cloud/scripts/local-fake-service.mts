// Runs the real service on this machine for testing a client against it: embedded Postgres, the real
// app and worker, and a FAKE model provider (every audio chunk "hears" one 5 s line; the chat model
// returns a fixed outcome). No OpenRouter key, no cost. Prints READY with the URL, a beta key and a
// test WAV, then waits for Ctrl-C.
//
//   pnpm exec tsx scripts/local-fake-service.mts
//   CLOUD_TEST_URL=http://localhost:8791 CLOUD_TEST_TOKEN=betakey CLOUD_TEST_AUDIO=<wav> \
//     cargo test -p skjald --lib live_ -- --ignored
process.env.DIARIZE_ENABLED = "0"; // the real diarizer spawns sherpa-onnx; speakers are covered by test/diarize.test.ts

import EmbeddedPostgres from "embedded-postgres";
import { serve } from "@hono/node-server";
import { execFileSync } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { createApp } from "../src/app.js";
import { loadConfig } from "../src/config.js";
import { createPool, migrate } from "../src/db.js";
import { OpenRouter } from "../src/openrouter.js";
import { startWorker } from "../src/worker.js";

const PORT = Number(process.env.PORT ?? 8791);
const PG_PORT = Number(process.env.PG_PORT ?? 54431);
const KEY = process.env.BETA_KEY ?? "betakey";

const fakeFetch = (async (url: string | URL | Request) => {
  if (String(url).endsWith("/audio/transcriptions")) {
    return Response.json({ segments: [{ start: 0, end: 5, text: "Anna said we ship on Friday." }], usage: { cost: 0 } });
  }
  return Response.json({
    choices: [{ message: { content: JSON.stringify({ summary: "The team agreed to ship on Friday.", decisions: [{ t: 0, text: "Ship on Friday" }], actions: [{ t: 3, text: "Prepare the release", owner: "Anna" }] }) } }],
    usage: { cost: 0 },
  });
}) as typeof fetch;

const dir = await mkdtemp(path.join(os.tmpdir(), "skjald-local-fake-"));
const pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: PG_PORT, persistent: false });
await pg.initialise();
await pg.start();
await pg.createDatabase("t");
const wav = path.join(dir, "tone.wav");
execFileSync("ffmpeg", ["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=70", wav]);
const cfg = loadConfig({
  NODE_ENV: "development",
  DEV_LOGIN: "1",
  DATABASE_URL: `postgres://t:t@localhost:${PG_PORT}/t`,
  OPENROUTER_API_KEY: "x",
  API_KEYS: `skjald:${KEY}`,
  DATA_DIR: path.join(dir, "data"),
  CHUNK_SECONDS: "30",
  CHUNK_OVERLAP_SECONDS: "2",
});
const pool = createPool(cfg.DATABASE_URL);
await migrate(pool);
const server = serve({ fetch: createApp(pool, cfg).fetch, port: PORT });
const stopWorker = startWorker(pool, new OpenRouter(cfg, fakeFetch), cfg);
console.log(`READY url=http://localhost:${PORT} key=${KEY} wav=${wav}`);

const stop = async () => {
  await stopWorker(2000).catch(() => {});
  server.close();
  await pool.end().catch(() => {});
  await pg.stop().catch(() => {});
  process.exit(0);
};
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
