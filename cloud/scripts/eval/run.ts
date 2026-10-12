// Real-meeting validation harness for Skjald Cloud. See cloud/docs/EVAL.md.
//
//   set -a; . cloud/.env; set +a
//   pnpm --dir cloud exec tsx scripts/eval/run.ts <audio-dir> [--out dir] [--consistency 180] ...
import { spawn, type ChildProcess } from "node:child_process";
import { openAsBlob } from "node:fs";
import { mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import pg from "pg";
import { detectSilences, planChunks, probeSeconds } from "../../src/chunk.js";
import { parseApiKeys } from "../../src/config.js";
import {
  DEFAULT_CRITERIA,
  cer,
  emptyGaps,
  joinText,
  joinTimes,
  parseLocalJson,
  parseSubtitles,
  renderReport,
  repeatedAtJoins,
  wer,
  type FileResult,
  type Line,
} from "./lib.js";

const AUDIO = /\.(mp3|m4a|wav|flac|ogg|opus|aac|mp4|mov|webm|caf|aiff?|wma|mkv)$/i;
const cloudDir = path.resolve(import.meta.dirname, "../..");

const { values: o, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    out: { type: "string", default: "eval-out" },
    url: { type: "string" },
    language: { type: "string", default: "auto" },
    chunk: { type: "string" },
    overlap: { type: "string" },
    consistency: { type: "string" },
    "url-b": { type: "string" },
    "local-json": { type: "string" },
    log: { type: "string" },
    synthetic: { type: "boolean", default: false },
    keep: { type: "boolean", default: false },
    timeout: { type: "string", default: "3600" },
    "no-gaps": { type: "boolean", default: false },
    "min-gap": { type: "string", default: "10" },
    help: { type: "boolean", default: false },
  },
});

if (o.help || positionals.length !== 1) {
  console.log(`usage: tsx scripts/eval/run.ts <audio-dir> [options]
  --out <dir>          report and transcripts (default eval-out)
  --url <url>          service (default $EVAL_SERVICE_URL or http://localhost:8787)
  --language <code>    sent to the service (default auto, as the app does)
  --chunk <s>          chunk size the SERVICE runs at, used to reproduce the join plan
                       (default $EVAL_CHUNK_SECONDS, $CHUNK_SECONDS or 300; set the same env on the service)
  --overlap <s>        overlap the service runs at (default $CHUNK_OVERLAP_SECONDS or 2)
  --consistency <s>    also run every file on a second service at this chunk size and compare the two transcripts
  --url-b <url>        use this already-running service for the second run instead of spawning one
  --local-json <path>  the app's transcripts.json (one audio file) or a directory of <name>.json; compared as "local Whisper"
  --log <file>         service stdout with job_done lines, when DATABASE_URL is not available
  --synthetic          label the report as synthetic audio
  --min-gap <s>        shortest stretch with no transcript line that counts as a gap (default 10; 5 is useful for timestamped 30 s windows)
  --keep               do not DELETE jobs afterwards
Key: $EVAL_API_KEY, else the first key in $API_KEYS. Cost/model/language from $DATABASE_URL (jobs table) or --log.
Next to <name>.<ext>: <name>.txt | .srt | .vtt = reference; <name>.local.json = local transcripts.json.`);
  process.exit(o.help ? 0 : 2);
}

const dir = path.resolve(positionals[0]!);
const urlA = (o.url ?? process.env.EVAL_SERVICE_URL ?? "http://localhost:8787").replace(/\/$/, "");
const key = process.env.EVAL_API_KEY ?? [...parseApiKeys(process.env.API_KEYS ?? "x:").keys()][0];
if (!key) throw new Error("Set EVAL_API_KEY or API_KEYS");
const chunkA = Number(o.chunk ?? process.env.EVAL_CHUNK_SECONDS ?? process.env.CHUNK_SECONDS ?? 300);
const overlap = Number(o.overlap ?? process.env.CHUNK_OVERLAP_SECONDS ?? 2);
const chunkB = o.consistency ? Number(o.consistency) : undefined;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ service plumbing

interface Svc {
  url: string;
  pool: pg.Pool | null;
  stop: () => Promise<void>;
}

async function waitHealthy(url: string, p?: ChildProcess) {
  for (let i = 0; i < 60; i++) {
    if (p && p.exitCode !== null) throw new Error("the spawned service exited");
    if (await fetch(`${url}/health`).then((r) => r.ok, () => false)) return;
    await sleep(500);
  }
  throw new Error(`${url} never became healthy`);
}

/** A second service at another chunk size. It needs its own database: two workers on one jobs table would steal each other's jobs. */
async function spawnB(chunk: number): Promise<Svc> {
  const base = process.env.DATABASE_URL;
  if (!base) throw new Error("--consistency needs DATABASE_URL (or pass --url-b)");
  const u = new URL(base);
  const dbB = `${u.pathname.slice(1)}_evalb`;
  const admin = new pg.Client({ connectionString: base });
  await admin.connect();
  await admin.query(`DROP DATABASE IF EXISTS "${dbB}" WITH (FORCE)`).catch(() => {});
  await admin.query(`CREATE DATABASE "${dbB}"`);
  await admin.end();
  u.pathname = `/${dbB}`;
  const port = 8800 + Math.floor(Math.random() * 150);
  const child = spawn(path.join(cloudDir, "node_modules/.bin/tsx"), ["src/index.ts"], {
    cwd: cloudDir,
    env: { ...process.env, PORT: String(port), METRICS_PORT: "0", DATABASE_URL: u.toString(), CHUNK_SECONDS: String(chunk), DATA_DIR: path.join(process.env.TMPDIR ?? "/tmp", `skjald-eval-b-${port}`) },
    stdio: ["ignore", "ignore", "inherit"],
  });
  process.on("exit", () => child.kill("SIGTERM"));
  const url = `http://localhost:${port}`;
  await waitHealthy(url, child);
  const pool = new pg.Pool({ connectionString: u.toString(), max: 2 });
  pool.on("error", () => {});
  return { url, pool, stop: async () => void child.kill("SIGTERM") };
}

const auth = { authorization: `Bearer ${key}` };

interface Done {
  lines: Line[];
  outcome: unknown;
  wall: number;
  costUsd: number | null;
  model: string | null;
  language: string | null;
  audioSeconds: number | null;
}

async function logCost(id: string): Promise<{ costUsd: number } | null> {
  if (!o.log) return null;
  for (const l of (await readFile(o.log, "utf8")).split("\n")) {
    if (!l.includes('"job_done"') || !l.includes(id)) continue;
    try {
      const j = JSON.parse(l.slice(l.indexOf("{")));
      if (j.id === id) return { costUsd: j.costUsd };
    } catch {}
  }
  return null;
}

async function runOne(svc: { url: string; pool: pg.Pool | null }, file: string): Promise<Done> {
  const t0 = Date.now();
  const form = new FormData();
  form.append("audio", await openAsBlob(file), path.basename(file));
  form.append("metadata", JSON.stringify({ language: o.language, vocabulary: [], markersMs: [], source: "mac" }));
  const sub = await fetch(`${svc.url}/v1/jobs`, { method: "POST", headers: auth, body: form });
  if (sub.status !== 202) throw new Error(`submit ${sub.status}: ${await sub.text()}`);
  const { jobId } = (await sub.json()) as { jobId: string };
  const deadline = t0 + Number(o.timeout) * 1000;
  for (;;) {
    if (Date.now() > deadline) throw new Error(`timed out; job ${jobId} left on the service`);
    const s = (await (await fetch(`${svc.url}/v1/jobs/${jobId}`, { headers: auth })).json()) as { status: string };
    if (s.status === "done") break;
    if (s.status === "failed") {
      const r = await fetch(`${svc.url}/v1/jobs/${jobId}/result`, { headers: auth });
      throw new Error(((await r.json()) as { error: string }).error);
    }
    await sleep(2000);
  }
  const wall = (Date.now() - t0) / 1000;
  const res = (await (await fetch(`${svc.url}/v1/jobs/${jobId}/result`, { headers: auth })).json()) as { transcript: Line[]; outcome: unknown };
  let meta = { costUsd: null as number | null, model: null as string | null, language: null as string | null, audioSeconds: null as number | null };
  if (svc.pool) {
    const { rows } = await svc.pool.query("SELECT cost_usd, model, language, audio_seconds FROM jobs WHERE id = $1", [jobId]);
    if (rows[0]) meta = { costUsd: Number(rows[0].cost_usd), model: rows[0].model, language: rows[0].language, audioSeconds: rows[0].audio_seconds };
  }
  if (meta.costUsd === null) meta.costUsd = (await logCost(jobId))?.costUsd ?? null;
  if (!o.keep) await fetch(`${svc.url}/v1/jobs/${jobId}`, { method: "DELETE", headers: auth });
  return { lines: res.transcript, outcome: res.outcome, wall, ...meta };
}

// ------------------------------------------------------------------ references

async function exists(p: string) {
  return readFile(p).then(() => true, () => false);
}

async function loadReference(base: string): Promise<string | null> {
  if (await exists(`${base}.txt`)) return readFile(`${base}.txt`, "utf8");
  for (const ext of ["srt", "vtt"]) if (await exists(`${base}.${ext}`)) return joinText(parseSubtitles(await readFile(`${base}.${ext}`, "utf8")));
  return null;
}

async function loadLocal(base: string, name: string, single: boolean): Promise<string | null> {
  const cands = [`${base}.local.json`];
  if (o["local-json"]) {
    const p = path.resolve(o["local-json"]);
    cands.unshift(p.endsWith(".json") ? (single ? p : path.join(path.dirname(p), `${name}.json`)) : path.join(p, `${name}.json`));
  }
  for (const c of cands) if (await exists(c)) return joinText(parseLocalJson(await readFile(c, "utf8")));
  return null;
}

// ------------------------------------------------------------------ main

const files = (await readdir(dir)).filter((f) => AUDIO.test(f)).sort();
if (!files.length) throw new Error(`No audio files in ${dir}`);
await mkdir(o.out!, { recursive: true });
const svcA: Svc = { url: urlA, pool: process.env.DATABASE_URL ? new pg.Pool({ connectionString: process.env.DATABASE_URL, max: 2 }) : null, stop: async () => {} };
svcA.pool?.on("error", () => {});
if (!svcA.pool && !o.log) console.warn("No DATABASE_URL and no --log: cost, model and language will be n/a");
let svcB: Svc | null = null;
if (chunkB) svcB = o["url-b"] ? { url: o["url-b"].replace(/\/$/, ""), pool: null, stop: async () => {} } : await spawnB(chunkB);

const results: FileResult[] = [];
for (const f of files) {
  const base = path.join(dir, f.replace(/\.[^.]+$/, ""));
  const name = f.replace(/\.[^.]+$/, "");
  const r: FileResult = { name: f, audioSeconds: 0, wallSeconds: 0, costUsd: null, model: null, language: null, chunks: 0, lines: 0, words: 0, werRef: null, cerRef: null, werLocal: null, werLocalVsRef: null, repeats: [], gaps: [], selfConsistency: null };
  results.push(r);
  try {
    console.error(`[${f}] submitting`);
    const audioPath = path.join(dir, f);
    r.audioSeconds = await probeSeconds(audioPath);
    const run = await runOne(svcA, audioPath);
    r.wallSeconds = run.wall;
    r.costUsd = run.costUsd;
    r.model = run.model;
    r.language = run.language;
    r.lines = run.lines.length;
    const text = joinText(run.lines);
    r.words = text.split(/\s+/).filter(Boolean).length;
    await writeFile(path.join(o.out!, `${name}.cloud.json`), JSON.stringify(run, null, 2));
    await writeFile(path.join(o.out!, `${name}.cloud.txt`), run.lines.map((l) => `[${l.start.toFixed(1)}] ${l.text}`).join("\n"));

    // Join quality, from the same plan the service made (same planChunks, same silencedetect pass over the same file).
    const silences = await detectSilences(audioPath, r.audioSeconds).catch(() => []);
    const plan = planChunks(r.audioSeconds, chunkA, overlap, silences);
    r.chunks = plan.length;
    const joins = joinTimes(plan);
    r.repeats = repeatedAtJoins(run.lines, joins, overlap);
    r.gaps = o["no-gaps"] ? [] : emptyGaps(run.lines, silences, r.audioSeconds, joins, Number(o["min-gap"]));

    const ref = await loadReference(base);
    const local = await loadLocal(base, name, files.length === 1);
    if (ref) {
      r.werRef = wer(ref, text);
      r.cerRef = cer(ref, text);
    }
    if (local) {
      r.werLocal = wer(local, text);
      if (ref) r.werLocalVsRef = wer(ref, local);
    }
    if (svcB) {
      console.error(`[${f}] second run at ${chunkB} s chunks`);
      const b = await runOne(svcB, audioPath);
      r.selfConsistency = { chunkA, chunkB: chunkB!, wer: wer(text, joinText(b.lines)), costB: b.costUsd };
      await writeFile(path.join(o.out!, `${name}.cloud-b.txt`), b.lines.map((l) => `[${l.start.toFixed(1)}] ${l.text}`).join("\n"));
    }
  } catch (e) {
    r.error = (e as Error).message;
    console.error(`[${f}] FAILED: ${r.error}`);
  }
}

const date = new Date().toISOString().slice(0, 10);
const md = renderReport(results, { date, serviceUrl: urlA, chunkSeconds: chunkA, overlapSeconds: overlap, chunkSecondsB: chunkB, synthetic: o.synthetic }, DEFAULT_CRITERIA);
const reportPath = path.join(o.out!, `eval-${date}.md`);
await writeFile(reportPath, md);
await writeFile(path.join(o.out!, `eval-${date}.json`), JSON.stringify(results, null, 2));
console.log(md);
console.error(`Report: ${reportPath}`);
await svcB?.stop();
await svcB?.pool?.end();
await svcA.pool?.end();
process.exit(results.some((r) => r.error) ? 1 : 0);
