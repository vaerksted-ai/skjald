// Pure diarization logic (no I/O, no native code), a port of the post-processing in
// frontend/src-tauri/src/audio/diarization.rs and audio/voiceprint.rs. Kept dependency-free so the
// worker process and the unit tests can both import it. Erasable TypeScript only.

export const EMBEDDING_MODEL_NAME = "nemo_en_titanet_small";
export const SAMPLE_RATE = 16000;
/** Same as the app: clustering threshold passed to sherpa-onnx's FastClustering, num_clusters = -1 (unknown). */
export const CLUSTER_THRESHOLD = 0.5;
/** App: INTRA_MEETING_MERGE_THRESHOLD. Two clusters of one run whose embeddings score >= this are one speaker. */
export const INTRA_MEETING_MERGE_THRESHOLD = 0.6;
/**
 * A cluster is noise and is folded into a real speaker when it has under SLIVER_MAX_SECONDS of speech, or under
 * SLIVER_MAX_SHARE of all speech and under SLIVER_TAIL_SECONDS (the app's rule, `absorb_sliver_clusters`, which
 * uses a 45 s ceiling). Here the ceiling is 120 s: windowed runs over about an hour split two voices into a tail
 * of 1-2 % clusters that last 30-100 s each (a 55 min two-person meeting came back with 20 speakers), which a 45 s
 * ceiling lets through. Someone who spoke over two minutes is kept.
 */
export const SLIVER_MAX_SECONDS = 3.0;
export const SLIVER_MAX_SHARE = 0.03;
export const SLIVER_TAIL_SECONDS = 120;
/** App: MAX_SPEAKERS. The most speakers one recording keeps; the rest, least speech first, fold into the nearest. */
export const MAX_SPEAKERS = 10;
/** App: voiceprint::MIN_ENROLLMENT_SECONDS. A cluster with less speech gets no embedding. */
export const MIN_EMBEDDING_SECONDS = 1.5;
/** App: voiceprint::MAX_EMBEDDING_CHUNK_SECONDS. TitaNet misbehaves on long inputs; chunks are averaged. */
export const MAX_EMBEDDING_CHUNK_SECONDS = 30;

export interface RawSegment {
  start: number;
  end: number;
  /** sherpa-onnx's cluster index. */
  speaker: number;
}
export interface Turn {
  start: number;
  end: number;
  speaker: string;
}
export interface Speaker {
  id: string;
  seconds: number;
  embedding: number[];
  embeddingModel: string;
}
export interface Embedder {
  /** One embedding for one stretch of 16 kHz mono audio, or null when the model has none. */
  embed(samples: Float32Array): Float32Array | number[] | null;
}

export function cosine(a: ArrayLike<number>, b: ArrayLike<number>): number {
  if (a.length !== b.length || a.length === 0) return 0;
  let dot = 0;
  let na = 0;
  let nb = 0;
  for (let i = 0; i < a.length; i++) {
    dot += a[i]! * b[i]!;
    na += a[i]! * a[i]!;
    nb += b[i]! * b[i]!;
  }
  if (na === 0 || nb === 0) return 0;
  return dot / (Math.sqrt(na) * Math.sqrt(nb));
}

export function l2normalise(v: ArrayLike<number>): number[] {
  let n = 0;
  for (let i = 0; i < v.length; i++) n += v[i]! * v[i]!;
  n = Math.sqrt(n);
  const out = Array.from(v);
  return n === 0 ? out : out.map((x) => x / n);
}

export function averageEmbeddings(list: ArrayLike<number>[]): number[] {
  const first = list[0];
  if (!first) return [];
  const sum = new Array<number>(first.length).fill(0);
  for (const e of list) for (let i = 0; i < sum.length; i++) sum[i]! += e[i] ?? 0;
  return sum.map((x) => x / list.length);
}

/** voiceprint::compute_embedding_chunked: 30 s chunks, each embedded, the chunk embeddings averaged. */
export function embedChunked(embedder: Embedder, audio: Float32Array): number[] | null {
  const chunk = MAX_EMBEDDING_CHUNK_SECONDS * SAMPLE_RATE;
  const parts: ArrayLike<number>[] = [];
  for (let i = 0; i < audio.length; i += chunk) {
    const e = embedder.embed(audio.subarray(i, Math.min(audio.length, i + chunk)));
    if (e && e.length) parts.push(e);
    if (audio.length <= chunk) break;
  }
  return parts.length ? averageEmbeddings(parts) : null;
}

/** Order of first appearance (by start time) of each cluster index. */
function firstAppearance(segments: RawSegment[]): number[] {
  const order: number[] = [];
  for (const s of [...segments].sort((a, b) => a.start - b.start)) if (!order.includes(s.speaker)) order.push(s.speaker);
  return order;
}

/** Port of merge_similar_clusters. Greedy in first-appearance order; embeddings are the RAW averaged ones. */
export function mergeSimilarClusters(segments: RawSegment[], emb: Map<number, number[]>): { segments: RawSegment[]; emb: Map<number, number[]> } {
  if (emb.size < 2) return { segments, emb };
  const canonical: number[] = [];
  const remap = new Map<number, number>();
  for (const c of firstAppearance(segments)) {
    const e = emb.get(c);
    if (!e) {
      remap.set(c, c);
      continue;
    }
    let best: [number, number] | null = null;
    for (const k of canonical) {
      const ke = emb.get(k);
      if (!ke) continue;
      const score = cosine(e, ke);
      if (!best || score > best[1]) best = [k, score];
    }
    if (best && best[1] >= INTRA_MEETING_MERGE_THRESHOLD) remap.set(c, best[0]);
    else {
      canonical.push(c);
      remap.set(c, c);
    }
  }
  const merged = new Map<number, number[]>();
  for (const k of canonical) {
    const e = emb.get(k);
    if (e) merged.set(k, e);
  }
  return { segments: segments.map((s) => ({ ...s, speaker: remap.get(s.speaker) ?? s.speaker })), emb: merged };
}

/**
 * Port of absorb_sliver_clusters. `maxSpeakers` is the person's count when they gave one: past it the
 * least-spoken clusters fold into the nearest kept one, so the count is a cap rather than a target.
 * Clamped to the app's own ceiling, since more voices than that are folded away anyway.
 */
export function absorbSliverClusters(
  segments: RawSegment[],
  emb: Map<number, number[]>,
  maxSpeakers = MAX_SPEAKERS,
): { segments: RawSegment[]; emb: Map<number, number[]> } {
  const dur = new Map<number, number>();
  for (const s of segments) dur.set(s.speaker, (dur.get(s.speaker) ?? 0) + Math.max(0, s.end - s.start));
  if (dur.size < 2) return { segments, emb };
  const total = [...dur.values()].reduce((a, b) => a + b, 0);
  if (total <= 0) return { segments, emb };
  // Past the cap, least speech first out (ties to the lower id, so the result is stable).
  const ranked = [...dur].sort((a, b) => b[1] - a[1] || a[0] - b[0]);
  const cap = Math.max(1, Math.min(maxSpeakers, MAX_SPEAKERS));
  const overCap = new Set(ranked.slice(cap).map(([c]) => c));
  const isSliver = (d: number) => d < SLIVER_MAX_SECONDS || (d < SLIVER_TAIL_SECONDS && d / total < SLIVER_MAX_SHARE);
  const folds = (c: number, d: number) => isSliver(d) || overCap.has(c);
  const majors = [...dur].filter(([c, d]) => !folds(c, d)).map(([c]) => c);
  if (!majors.length) return { segments, emb };
  const remap = new Map<number, number>();
  for (const [c, d] of dur) {
    if (!folds(c, d)) continue;
    let target: number | null = null;
    const e = emb.get(c);
    if (e) {
      let best = -Infinity;
      for (const m of majors) {
        const me = emb.get(m);
        if (!me) continue;
        const score = cosine(e, me);
        if (score > best) {
          best = score;
          target = m;
        }
      }
    }
    if (target === null) {
      const sliverStart = Math.min(...segments.filter((s) => s.speaker === c).map((s) => s.start));
      let bestDist = Infinity;
      for (const s of segments) {
        if (!majors.includes(s.speaker)) continue;
        const dist = Math.abs(s.start - sliverStart);
        if (dist < bestDist) {
          bestDist = dist;
          target = s.speaker;
        }
      }
    }
    if (target !== null) remap.set(c, target);
  }
  if (!remap.size) return { segments, emb };
  const out = new Map([...emb].filter(([c]) => !remap.has(c)));
  return { segments: segments.map((s) => ({ ...s, speaker: remap.get(s.speaker) ?? s.speaker })), emb: out };
}

/**
 * One embedding per cluster of `segs` (all of a speaker's speech, longest segments first, capped at
 * `maxEmbedSeconds`, chunked and averaged as the app does). `samples` is the audio the segment times
 * are measured against (`offsetSeconds` is where it starts in the whole recording). A cluster with
 * under 1.5 s of speech has none.
 */
export function clusterEmbeddings(
  segs: RawSegment[],
  samples: Float32Array,
  embedder: Embedder,
  maxEmbedSeconds = 600,
  offsetSeconds = 0,
): Map<number, number[]> {
  const ranges = new Map<number, [number, number][]>();
  for (const s of segs) {
    const a = Math.min(samples.length, Math.max(0, Math.floor((s.start - offsetSeconds) * SAMPLE_RATE)));
    const b = Math.min(samples.length, Math.max(0, Math.floor((s.end - offsetSeconds) * SAMPLE_RATE)));
    if (b > a) (ranges.get(s.speaker) ?? ranges.set(s.speaker, []).get(s.speaker)!).push([a, b]);
  }
  const emb = new Map<number, number[]>();
  for (const [c, rs] of ranges) {
    const total = rs.reduce((n, [a, b]) => n + (b - a), 0);
    if (total / SAMPLE_RATE < MIN_EMBEDDING_SECONDS) continue;
    // Cap: keep the longest stretches until the budget is spent, then restore time order.
    let used = 0;
    const budget = maxEmbedSeconds * SAMPLE_RATE;
    const kept = [...rs]
      .sort((x, y) => y[1] - y[0] - (x[1] - x[0]))
      .filter(([a, b]) => (used + (b - a) <= budget ? ((used += b - a), true) : false))
      .sort((x, y) => x[0] - y[0]);
    if (!kept.length) continue;
    const joined = new Float32Array(used);
    let o = 0;
    for (const [a, b] of kept) {
      joined.set(samples.subarray(a, b), o);
      o += b - a;
    }
    const e = embedChunked(embedder, joined);
    if (e) emb.set(c, e);
  }
  return emb;
}

/**
 * From segments with per-cluster embeddings to a DiarizeResult-shaped value: the app's merge and
 * sliver steps, then ids S1, S2... by first appearance. Embeddings in the output are L2-normalised;
 * the merge and sliver steps use the raw ones, like the app. A speaker with no embedding gets `[]`.
 */
export function finishResult(
  segs: RawSegment[],
  embeddings: Map<number, number[]>,
  maxSpeakers = MAX_SPEAKERS,
): { turns: Turn[]; speakers: Speaker[] } {
  if (!segs.length) return { turns: [], speakers: [] };
  let emb = embeddings;
  let cur: RawSegment[] = segs;
  ({ segments: cur, emb } = mergeSimilarClusters(cur, emb));
  ({ segments: cur, emb } = absorbSliverClusters(cur, emb, maxSpeakers));

  const ids = new Map<number, string>();
  for (const c of firstAppearance(cur)) ids.set(c, `S${ids.size + 1}`);
  const turns: Turn[] = cur.map((s) => ({ start: s.start, end: s.end, speaker: ids.get(s.speaker)! }));
  const seconds = new Map<string, number>();
  for (const t of turns) seconds.set(t.speaker, (seconds.get(t.speaker) ?? 0) + (t.end - t.start));
  const speakers: Speaker[] = [];
  for (const [c, id] of ids) {
    const e = emb.get(c);
    speakers.push({
      id,
      seconds: Math.round((seconds.get(id) ?? 0) * 100) / 100,
      embedding: e ? l2normalise(e) : [],
      embeddingModel: EMBEDDING_MODEL_NAME,
    });
  }
  return { turns, speakers };
}

/** From sherpa-onnx's raw segments for the whole audio plus the audio to a DiarizeResult-shaped value. */
export function buildResult(
  raw: RawSegment[],
  samples: Float32Array,
  embedder: Embedder,
  maxEmbedSeconds = 600,
  maxSpeakers = MAX_SPEAKERS,
): { turns: Turn[]; speakers: Speaker[] } {
  const segs = raw.filter((s) => s.end > s.start).sort((a, b) => a.start - b.start);
  return finishResult(segs, clusterEmbeddings(segs, samples, embedder, maxEmbedSeconds), maxSpeakers);
}

/** Cluster ids are per window in sherpa-onnx; this keeps two windows' clusters apart. */
export const WINDOW_CLUSTER_STRIDE = 1000;
