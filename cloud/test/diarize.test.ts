// Diarization: unit tests (always run) and an integration test on synthetic speech made with macOS `say`
// (skipped when the models, `say` or ffmpeg are missing: `pnpm fetch-models` to get the models).
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import EmbeddedPostgres from "embedded-postgres";
import { createApp } from "../src/app.js";
import { loadConfig } from "../src/config.js";
import { createPool, migrate, type Pool } from "../src/db.js";
import { assignSpeakers, diarize, modelsPresent } from "../src/diarize.js";
import {
  absorbSliverClusters,
  buildResult,
  cosine,
  embedChunked,
  finishResult,
  l2normalise,
  MAX_SPEAKERS,
  WINDOW_CLUSTER_STRIDE,
  mergeSimilarClusters,
  type Embedder,
} from "../src/diarize-core.js";

describe("windows", () => {
  // Two windows, each numbering its clusters from 0. The voice with embedding [1, 0] speaks in both.
  const voiceA = [1, 0];
  const voiceB = [0, 1];
  const segs = [
    { start: 0, end: 60, speaker: 0 },
    { start: 60, end: 120, speaker: 1 },
    { start: 1200, end: 1260, speaker: WINDOW_CLUSTER_STRIDE + 0 },
    { start: 1260, end: 1320, speaker: WINDOW_CLUSTER_STRIDE + 1 },
  ];

  it("joins a voice that returns in a later window and keeps a different voice apart", () => {
    const emb = new Map<number, number[]>([
      [0, voiceA],
      [1, voiceB],
      [WINDOW_CLUSTER_STRIDE + 0, voiceB], // the second window numbers the voices the other way round
      [WINDOW_CLUSTER_STRIDE + 1, voiceA],
    ]);
    const { turns, speakers } = finishResult(segs, emb);
    expect(speakers.map((s) => s.id)).toEqual(["S1", "S2"]);
    expect(turns.map((t) => t.speaker)).toEqual(["S1", "S2", "S2", "S1"]);
  });

  it("does not join two voices that sound different", () => {
    const emb = new Map<number, number[]>([
      [0, voiceA],
      [1, voiceB],
      [WINDOW_CLUSTER_STRIDE + 0, [0.7, 0.7]],
      [WINDOW_CLUSTER_STRIDE + 1, [-1, 0]],
    ]);
    expect(finishResult(segs, emb).speakers.length).toBeGreaterThan(2);
  });
});

const line = (start: number, end: number, text = "x") => ({ start, end, speaker: null as string | null, text });

describe("assignSpeakers", () => {
  const turns = [
    { start: 0, end: 10, speaker: "S1" },
    { start: 10, end: 20, speaker: "S2" },
  ];
  it("takes the speaker with the largest overlap", () => {
    const out = assignSpeakers([line(0, 4), line(8, 17), line(9, 12), line(12, 19)], turns);
    expect(out.map((l) => l.speaker)).toEqual(["S1", "S2", "S2", "S2"]);
  });
  it("sums overlap over several turns of one speaker", () => {
    const t = [
      { start: 0, end: 3, speaker: "S1" },
      { start: 3, end: 5, speaker: "S2" },
      { start: 5, end: 8, speaker: "S1" },
    ];
    expect(assignSpeakers([line(0, 8)], t)[0]!.speaker).toBe("S1");
  });
  it("gives null where nothing overlaps, and keeps the other fields", () => {
    const out = assignSpeakers([line(30, 40, "hello")], turns);
    expect(out[0]).toEqual({ start: 30, end: 40, speaker: null, text: "hello" });
  });
  it("handles a zero-length line and no turns at all", () => {
    expect(assignSpeakers([line(12, 12)], turns)[0]!.speaker).toBe("S2");
    expect(assignSpeakers([line(1, 2)], [])[0]!.speaker).toBeNull();
  });
});

// A fake extractor: the "voice" is encoded in the sample value, so the embedding is a one-hot-ish vector.
const SR = 16000;
const fakeEmbedder: Embedder = {
  embed(chunk) {
    const v = Math.round(chunk[0]!); // 1 -> speaker A, 2 -> speaker B, 3 -> A-like
    const e = new Float32Array(4);
    if (v === 1) e.set([3, 0.1, 0, 0]);
    else if (v === 2) e.set([0, 0, 3, 0.1]);
    else if (v === 3) e.set([2.9, 0.4, 0, 0]);
    return e;
  },
};
function audioWith(parts: Array<[number, number, number]>, seconds: number) {
  const a = new Float32Array(Math.ceil(seconds * SR));
  for (const [s, e, v] of parts) a.fill(v, Math.floor(s * SR), Math.floor(e * SR));
  return a;
}

describe("buildResult (sherpa output mapping, fake extractor)", () => {
  it("numbers speakers by first appearance, keeps ids stable between turns and speakers, L2-normalises", () => {
    // sherpa cluster 5 speaks first, cluster 2 second.
    const raw = [
      { start: 0, end: 4, speaker: 5 },
      { start: 5, end: 9, speaker: 2 },
      { start: 10, end: 13, speaker: 5 },
    ];
    const samples = audioWith([[0, 4, 1], [5, 9, 2], [10, 13, 1]], 14);
    const r = buildResult(raw, samples, fakeEmbedder);
    expect(r.turns.map((t) => t.speaker)).toEqual(["S1", "S2", "S1"]);
    expect(r.speakers.map((s) => s.id)).toEqual(["S1", "S2"]);
    expect(r.speakers[0]!.seconds).toBeCloseTo(7);
    for (const s of r.speakers) {
      expect(s.embedding).toHaveLength(4);
      expect(Math.hypot(...s.embedding)).toBeCloseTo(1, 5);
      expect(s.embeddingModel).toBe("nemo_en_titanet_small");
    }
    expect(cosine(r.speakers[0]!.embedding, r.speakers[1]!.embedding)).toBeLessThan(0.1);
  });
  it("merges two clusters of one voice (cosine >= 0.6) like the app", () => {
    const raw = [
      { start: 0, end: 4, speaker: 0 },
      { start: 5, end: 9, speaker: 1 },
    ];
    const r = buildResult(raw, audioWith([[0, 4, 1], [5, 9, 3]], 10), fakeEmbedder);
    expect(r.speakers).toHaveLength(1);
    expect(new Set(r.turns.map((t) => t.speaker))).toEqual(new Set(["S1"]));
  });
  it("folds a sliver into the nearest real speaker and gives a speaker under 1.5 s no embedding", () => {
    const raw = [
      { start: 0, end: 20, speaker: 0 },
      { start: 21, end: 22, speaker: 1 }, // 1 s: sliver (<3 s)
      { start: 23, end: 43, speaker: 2 },
    ];
    const r = buildResult(raw, audioWith([[0, 20, 1], [21, 22, 2], [23, 43, 2]], 44), fakeEmbedder);
    expect(r.speakers.map((s) => s.id)).toEqual(["S1", "S2"]);
    expect(r.turns).toHaveLength(3);
    const lone = buildResult([{ start: 0, end: 1, speaker: 0 }], audioWith([[0, 1, 1]], 2), fakeEmbedder);
    expect(lone.speakers[0]!.embedding).toEqual([]);
  });
  it("returns nothing for no segments", () => {
    expect(buildResult([], new Float32Array(10), fakeEmbedder)).toEqual({ turns: [], speakers: [] });
  });
  it("caps a speaker's audio for the embedding, keeping the longest stretches", () => {
    const calls: number[] = [];
    const spy: Embedder = { embed: (c) => (calls.push(c.length), new Float32Array([1, 0])) };
    const raw = [0, 1, 2].map((i) => ({ start: i * 20, end: i * 20 + 15, speaker: 0 }));
    buildResult(raw, new Float32Array(61 * SR).fill(1), spy, 30);
    expect(calls.reduce((a, b) => a + b, 0)).toBe(30 * SR); // two 15 s stretches, one chunk
  });
});

describe("over-splitting", () => {
  // A 55 min two-person meeting, windowed: two real voices plus a tail of small clusters, each a few percent or less.
  const shares = [1580, 880, 330, 100, 90, 70, 60, 55, 50, 40, 35, 30, 25, 20, 15, 10, 8, 6, 4, 2]; // seconds, 20 clusters
  const build = () => {
    let t = 0;
    const segs = shares.map((d, i) => ({ start: t, end: (t += d), speaker: i }));
    // Every cluster has its own direction (cosine 0 to the others), so the merge step cannot join them: only the share rule can.
    const emb = new Map<number, number[]>(segs.map((s, i) => [i, shares.map((_, k) => (k === i ? 1 : 0))]));
    return { segs, emb };
  };

  it("folds a tail of small clusters into the two real speakers", () => {
    const { segs, emb } = build();
    const r = finishResult(segs, emb);
    // 3 % of 3330 s is 100 s: everything under it folds. The 330 s cluster (about 10 %) and the two big ones stay.
    expect(r.speakers.length).toBeLessThanOrEqual(4);
    expect(r.speakers.reduce((n, s) => n + s.seconds, 0)).toBeCloseTo(shares.reduce((a, b) => a + b, 0), 0);
  });

  it("never keeps more than MAX_SPEAKERS, however the speech is spread", () => {
    // 30 clusters of 100 s each: none is under 3 % (each is 3.3 %), so only the cap can fold them.
    const segs = Array.from({ length: 30 }, (_, i) => ({ start: i * 100, end: i * 100 + 100, speaker: i }));
    const emb = new Map<number, number[]>(segs.map((s, i) => [i, [Math.cos(i), Math.sin(i), 0]]));
    const out = absorbSliverClusters(segs, emb);
    expect(new Set(out.segments.map((s) => s.speaker)).size).toBe(MAX_SPEAKERS);
  });

  it("the person's count caps the voices kept, and auto leaves them alone", () => {
    // Six clusters of 100 s each: none is a sliver, so only the person's number can fold them.
    const segs = Array.from({ length: 6 }, (_, i) => ({ start: i * 100, end: i * 100 + 100, speaker: i }));
    const emb = new Map<number, number[]>(segs.map((s, i) => [i, [Math.cos(i), Math.sin(i), 0]]));
    expect(new Set(absorbSliverClusters(segs, emb).segments.map((s) => s.speaker)).size).toBe(6);
    const capped = finishResult(segs, emb, 3);
    expect(capped.speakers.length).toBe(3);
    expect(capped.speakers.reduce((n, s) => n + s.seconds, 0)).toBeCloseTo(600, 0);
  });

  it("keeps a third person who really spoke (over two minutes) in a long recording", () => {
    const segs = [
      { start: 0, end: 3000, speaker: 0 },
      { start: 3000, end: 6000, speaker: 1 },
      { start: 6000, end: 6150, speaker: 2 }, // 150 s: 2.4 % of the whole, but over the 120 s ceiling
    ];
    const out = absorbSliverClusters(segs, new Map([[0, [1, 0]], [1, [0, 1]], [2, [0.5, 0.5]]]));
    expect(new Set(out.segments.map((s) => s.speaker)).size).toBe(3);
  });
});

describe("embedding helpers", () => {
  it("chunks long audio at 30 s and averages the chunk embeddings", () => {
    const sizes: number[] = [];
    const e: Embedder = { embed: (c) => (sizes.push(c.length), new Float32Array([sizes.length, 0])) };
    const out = embedChunked(e, new Float32Array(70 * SR));
    expect(sizes).toEqual([30 * SR, 30 * SR, 10 * SR]);
    expect(out).toEqual([2, 0]);
  });
  it("mergeSimilarClusters and absorbSliverClusters leave a single speaker alone", () => {
    const seg = [{ start: 0, end: 5, speaker: 0 }];
    const emb = new Map([[0, [1, 0]]]);
    expect(mergeSimilarClusters(seg, emb).segments).toEqual(seg);
    expect(absorbSliverClusters(seg, emb).segments).toEqual(seg);
    expect(l2normalise([3, 4])).toEqual([0.6, 0.8]);
  });
});

describe("diarize() never throws", () => {
  it("returns null for a missing file or a disabled feature", async () => {
    expect(await diarize("/nonexistent/file.m4a", { durationSeconds: 10 })).toBeNull();
    const prev = process.env.DIARIZE_ENABLED;
    process.env.DIARIZE_ENABLED = "0";
    expect(await diarize("/x.m4a", { durationSeconds: 10 })).toBeNull();
    if (prev === undefined) delete process.env.DIARIZE_ENABLED;
    else process.env.DIARIZE_ENABLED = prev;
  }, 60_000);
  it("returns null when the audio is longer than DIARIZE_MAX_SECONDS", async () => {
    process.env.DIARIZE_MAX_SECONDS = "5";
    try {
      expect(await diarize("/x.m4a", { durationSeconds: 60 })).toBeNull();
    } finally {
      delete process.env.DIARIZE_MAX_SECONDS;
    }
  });
});

// ---- integration on synthetic speech -------------------------------------------------------
const haveSay = (() => {
  try {
    execFileSync("say", ["-v", "Samantha", "-o", path.join(tmpdir(), "diarize-probe.aiff"), "x"], { stdio: "ignore" });
    execFileSync("ffmpeg", ["-version"], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
})();
const runIntegration = modelsPresent() && haveSay;

function tts(dir: string, voice: string, text: string, name: string): Float32Array {
  const aiff = path.join(dir, `${name}.aiff`);
  const f32 = path.join(dir, `${name}.f32`);
  execFileSync("say", ["-v", voice, "-o", aiff, text]);
  execFileSync("ffmpeg", ["-v", "error", "-y", "-i", aiff, "-ac", "1", "-ar", "16000", "-f", "f32le", f32]);
  const b = readFileSync(f32);
  return new Float32Array(b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength));
}
function writeWav(file: string, samples: Float32Array) {
  const raw = path.join(path.dirname(file), "mix.f32");
  writeFileSync(raw, Buffer.from(samples.buffer, samples.byteOffset, samples.byteLength));
  execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "f32le", "-ar", "16000", "-ac", "1", "-i", raw, file]);
}

describe.skipIf(!runIntegration)("diarize() on two synthetic voices", () => {
  // vitest.config.ts turns diarization off for the whole suite; this is where it is tested for real.
  let previousEnabled: string | undefined;
  beforeAll(() => {
    previousEnabled = process.env.DIARIZE_ENABLED;
    process.env.DIARIZE_ENABLED = "1";
  });
  afterAll(() => {
    if (previousEnabled === undefined) delete process.env.DIARIZE_ENABLED;
    else process.env.DIARIZE_ENABLED = previousEnabled;
  });
  it("finds 2 speakers, assigns the right lines and returns comparable embeddings", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "diarize-"));
    try {
      const script: Array<[string, string]> = [
        ["Samantha", "Good morning everyone. Thanks for joining the call today. Let us start with the budget review for the third quarter."],
        ["Daniel", "Certainly. The numbers look healthy this month. Revenue is up four percent and the costs are flat across every department."],
        ["Samantha", "That is great news. Please send the final report to the whole team before the end of the week, and book the next meeting."],
        ["Daniel", "I will do that tomorrow morning. I also want to raise one concern about the hiring plan for the next quarter."],
      ];
      const gap = new Float32Array(Math.round(1.2 * SR));
      const parts: Float32Array[] = [gap];
      const lines: Array<{ start: number; end: number; speaker: string | null; text: string; voice: string }> = [];
      let t = gap.length;
      script.forEach(([voice, text], i) => {
        const a = tts(dir, voice, text, `l${i}`);
        lines.push({ start: t / SR, end: (t + a.length) / SR, speaker: null, text, voice });
        parts.push(a, gap);
        t += a.length + gap.length;
      });
      const all = new Float32Array(t);
      let o = 0;
      for (const p of parts) (all.set(p, o), (o += p.length));
      const wav = path.join(dir, "mix.wav");
      writeWav(wav, all);

      const r = await diarize(wav, { durationSeconds: t / SR });
      expect(r).not.toBeNull();
      expect(r!.speakers).toHaveLength(2);
      for (const s of r!.speakers) {
        expect(s.embedding.length).toBeGreaterThan(100); // TitaNet small: 192
        expect(Math.hypot(...s.embedding)).toBeCloseTo(1, 4);
        expect(s.embeddingModel).toBe("nemo_en_titanet_small");
      }
      expect(new Set(r!.turns.map((x) => x.speaker))).toEqual(new Set(r!.speakers.map((s) => s.id)));
      const out = assignSpeakers(lines, r!.turns);
      const sam = out.filter((l) => (l as { voice: string }).voice === "Samantha").map((l) => l.speaker);
      const dan = out.filter((l) => (l as { voice: string }).voice === "Daniel").map((l) => l.speaker);
      expect(sam[0]).not.toBeNull();
      expect(new Set(sam).size).toBe(1); // the same voice saying two separate things: same id
      expect(new Set(dan).size).toBe(1);
      expect(sam[0]).not.toBe(dan[0]);
      expect(sam[0]).toBe("S1"); // Samantha spoke first
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }, 400_000);

  it("stops promptly when the signal aborts, and returns null", async () => {
    const dir = mkdtempSync(path.join(tmpdir(), "diarize-"));
    try {
      const a = tts(dir, "Samantha", "This is a sentence that is spoken once. ".repeat(40), "long");
      const wav = path.join(dir, "long.wav");
      writeWav(wav, a);
      const ac = new AbortController();
      const started = Date.now();
      const p = diarize(wav, { durationSeconds: a.length / SR, signal: ac.signal });
      setTimeout(() => ac.abort(), 300);
      expect(await p).toBeNull();
      expect(Date.now() - started).toBeLessThan(3000);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }, 60_000);
});

// ---- the result route (embedded Postgres on this agent's own port) ----------------------------
describe("GET /v1/jobs/{id}/result with speakers", () => {
  let pg: EmbeddedPostgres;
  let pool: Pool;
  let app: ReturnType<typeof createApp>;
  const dir = mkdtempSync(path.join(tmpdir(), "diarize-pg-"));
  beforeAll(async () => {
    pg = new EmbeddedPostgres({ databaseDir: path.join(dir, "pg"), user: "t", password: "t", port: 54404, persistent: false });
    await pg.initialise();
    await pg.start();
    await pg.createDatabase("t");
    const cfg = loadConfig({ DATABASE_URL: "postgres://t:t@localhost:54404/t", OPENROUTER_API_KEY: "x", API_KEYS: "skjald:k", DATA_DIR: path.join(dir, "data") });
    pool = createPool(cfg.DATABASE_URL);
    await migrate(pool);
    app = createApp(pool, cfg);
  }, 120_000);
  afterAll(async () => {
    await pool?.end();
    await pg?.stop();
    rmSync(dir, { recursive: true, force: true });
  });
  const outcome = { summary: "s", decisions: [], actions: [] };
  const get = (id: string) => app.request(`/v1/jobs/${id}/result`, { headers: { Authorization: "Bearer k" } });

  it("returns speakers as stored, and [] for a job without any", async () => {
    const speakers = [{ id: "S1", seconds: 12.5, embedding: [0.6, 0.8], embeddingModel: "nemo_en_titanet_small" }];
    const t = JSON.stringify([{ start: 0, end: 1, speaker: "S1", text: "hi" }]);
    const a = await pool.query(
      "INSERT INTO jobs (app_id, status, request, transcript, outcome, speakers) VALUES ('skjald','done','{}',$1,$2,$3) RETURNING id",
      [t, JSON.stringify(outcome), JSON.stringify(speakers)],
    );
    const b = await pool.query("INSERT INTO jobs (app_id, status, request, transcript, outcome) VALUES ('skjald','done','{}',$1,$2) RETURNING id", [t, JSON.stringify(outcome)]);
    const ra = await get(a.rows[0].id);
    expect(ra.status).toBe(200);
    const ja = (await ra.json()) as { transcript: { speaker: string }[]; speakers: unknown[] };
    expect(ja.speakers).toEqual(speakers);
    expect(ja.transcript[0]!.speaker).toBe("S1");
    expect(((await (await get(b.rows[0].id)).json()) as { speakers: unknown[] }).speakers).toEqual([]);
  });
});
