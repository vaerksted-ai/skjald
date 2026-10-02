// Pure functions of the evaluation harness: text normalisation, WER/CER, reference parsing,
// the reference-free join-quality checks and the report. No I/O, so test/eval-*.test.ts covers them.

export interface Line {
  start: number;
  end: number;
  text: string;
}

// ---------------------------------------------------------------- normalisation

/**
 * Minimal normalisation for comparing two transcripts: NFC, lower case, apostrophes dropped
 * ("don't" -> "dont"), every other non letter/digit character is a word break (so "e-mail" is
 * two words and "3,5" is "3 5"), whitespace collapsed.
 *
 * NOT handled: digits vs spelled-out numbers ("12" vs "tolv"), "10 %" vs "ti procent",
 * abbreviations, compounds split differently (Danish "sommerferie" vs "sommer ferie"), spelling
 * variants, filler words ("øh", "uh"), and speaker labels. These count as errors. Expect WER to
 * be a few points pessimistic on real speech because of them.
 */
export function normalizeWords(text: string): string[] {
  return text
    .normalize("NFC")
    .toLowerCase()
    .replace(/['’‘`]/g, "")
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .split(" ")
    .filter(Boolean);
}

// ---------------------------------------------------------------- Levenshtein

export interface Distance {
  distance: number;
  subs: number;
  ins: number;
  del: number;
}

/**
 * Edit distance between two sequences (any comparable items), with the substitution /
 * insertion / deletion split recovered by a traceback. `ref` is the truth: an insertion is
 * a word the hypothesis added, a deletion one it lost. O(n*m) time; the traceback table is a
 * Uint8Array so a 10k x 10k word comparison (a long meeting) stays under 100 MB.
 */
export function editDistance<T>(ref: readonly T[], hyp: readonly T[]): Distance {
  const n = ref.length;
  const m = hyp.length;
  if (n === 0) return { distance: m, subs: 0, ins: m, del: 0 };
  if (m === 0) return { distance: n, subs: 0, ins: 0, del: n };
  const w = m + 1;
  const back = new Uint8Array((n + 1) * w); // 0 match/sub (diagonal), 1 deletion (up), 2 insertion (left)
  let prev = new Int32Array(w);
  let cur = new Int32Array(w);
  for (let j = 0; j <= m; j++) {
    prev[j] = j;
    back[j] = 2;
  }
  for (let i = 1; i <= n; i++) {
    cur[0] = i;
    back[i * w] = 1;
    const r = ref[i - 1];
    for (let j = 1; j <= m; j++) {
      const diag = prev[j - 1]! + (r === hyp[j - 1] ? 0 : 1);
      const up = prev[j]! + 1;
      const left = cur[j - 1]! + 1;
      if (diag <= up && diag <= left) {
        cur[j] = diag;
        back[i * w + j] = 0;
      } else if (up <= left) {
        cur[j] = up;
        back[i * w + j] = 1;
      } else {
        cur[j] = left;
        back[i * w + j] = 2;
      }
    }
    [prev, cur] = [cur, prev];
  }
  let i = n;
  let j = m;
  let subs = 0;
  let ins = 0;
  let del = 0;
  while (i > 0 || j > 0) {
    const b = back[i * w + j];
    if (i > 0 && j > 0 && b === 0) {
      if (ref[i - 1] !== hyp[j - 1]) subs++;
      i--;
      j--;
    } else if (i > 0 && (b === 1 || j === 0)) {
      del++;
      i--;
    } else {
      ins++;
      j--;
    }
  }
  return { distance: subs + ins + del, subs, ins, del };
}

export interface ErrorRate extends Distance {
  /** distance / reference length. Can exceed 1. */
  rate: number;
  refLength: number;
}

export function wer(reference: string, hypothesis: string): ErrorRate {
  const r = normalizeWords(reference);
  const h = normalizeWords(hypothesis);
  const d = editDistance(r, h);
  return { ...d, refLength: r.length, rate: r.length ? d.distance / r.length : h.length ? 1 : 0 };
}

/** Character error rate over the normalised text (single spaces kept). Skipped above `maxChars` (O(n^2)). */
export function cer(reference: string, hypothesis: string, maxChars = 40000): ErrorRate | null {
  const r = [...normalizeWords(reference).join(" ")];
  const h = [...normalizeWords(hypothesis).join(" ")];
  if (r.length > maxChars || h.length > maxChars) return null;
  const d = editDistance(r, h);
  return { ...d, refLength: r.length, rate: r.length ? d.distance / r.length : h.length ? 1 : 0 };
}

// ---------------------------------------------------------------- reference parsing

function clock(s: string): number {
  const parts = s.trim().replace(",", ".").split(":").map(Number);
  return parts.reduce((a, p) => a * 60 + p, 0);
}

/** Text of an SRT or WebVTT file: cue numbers, timings, headers and tags removed. Lines kept with their times. */
export function parseSubtitles(raw: string): Line[] {
  const out: Line[] = [];
  const blocks = raw.replace(/\r/g, "").replace(/^﻿/, "").split(/\n{2,}/);
  for (const block of blocks) {
    const rows = block.split("\n");
    const ti = rows.findIndex((r) => r.includes("-->"));
    if (ti < 0) continue; // WEBVTT header, NOTE, STYLE
    const [a, b] = rows[ti]!.split("-->");
    const text = rows
      .slice(ti + 1)
      .join(" ")
      .replace(/<[^>]+>/g, "")
      .replace(/\{[^}]*\}/g, "")
      .replace(/\s+/g, " ")
      .trim();
    if (text) out.push({ start: clock(a!), end: clock(b!.trim().split(/\s/)[0]!), text });
  }
  return out;
}

/** The app's transcripts.json (audio/common.rs write_transcripts_json): {segments: [{text, audio_start_time, audio_end_time, ...}]}. Times are seconds, may be missing. */
export function parseLocalJson(raw: string): Line[] {
  const j = JSON.parse(raw) as { segments?: Array<{ text?: unknown; audio_start_time?: unknown; audio_end_time?: unknown; sequence_id?: unknown }> };
  if (!Array.isArray(j.segments)) throw new Error("Not a transcripts.json: no 'segments' array");
  const segs = j.segments.map((s, i) => ({ s, i }));
  segs.sort((a, b) => Number(a.s.sequence_id ?? a.i) - Number(b.s.sequence_id ?? b.i));
  return segs
    .map(({ s }) => ({ start: typeof s.audio_start_time === "number" ? s.audio_start_time : 0, end: typeof s.audio_end_time === "number" ? s.audio_end_time : 0, text: String(s.text ?? "").trim() }))
    .filter((l) => l.text);
}

export const joinText = (lines: Line[]) => lines.map((l) => l.text).join(" ");

// ---------------------------------------------------------------- join quality

export interface Silence {
  start: number;
  end: number;
}

/** Times (recording clock, seconds) of the joins: the start of every chunk after the first. */
export const joinTimes = (plan: Array<{ offset: number }>): number[] => plan.slice(1).map((p) => p.offset);

export interface RepeatIssue {
  join: number;
  ngram: string;
  words: number;
  /** Approximate times of the two occurrences. */
  at: [number, number];
}

interface TimedWord {
  w: string;
  t: number;
}

/** Words of lines with each word dated by linear interpolation inside its line. */
export function timedWords(lines: Line[]): TimedWord[] {
  const out: TimedWord[] = [];
  for (const l of lines) {
    const ws = normalizeWords(l.text);
    ws.forEach((w, i) => out.push({ w, t: l.start + ((l.end - l.start) * i) / Math.max(1, ws.length) }));
  }
  return out;
}

/**
 * Repeated runs of >= `minWords` words that straddle a join: the same words twice within
 * `maxGap` words, the first starting before the join (plus the overlap) and the second at or
 * after it, with at most `maxBetween` (8) other words between the two copies: an unmerged overlap repeats
 * immediately, whereas the same phrase a whole sentence later is just a speaker saying it again. Counted in
 * words, not seconds, because times inside a line are interpolated. A run of one repeated word ("ja ja ja")
 * is speech, not a join artefact, so runs need at least two distinct words. Real repetition
 * across a join ("vi skal, vi skal ...") is possible and will be flagged: the report lists the text so it can be judged.
 */
export function repeatedAtJoins(lines: Line[], joins: number[], overlap = 2, minWords = 3, maxGap = 40, reach = 20, maxBetween = 8): RepeatIssue[] {
  const words = timedWords(lines);
  const issues: RepeatIssue[] = [];
  for (const join of joins) {
    const idx = words.map((x, i) => ({ x, i })).filter(({ x }) => x.t >= join - reach && x.t <= join + reach + overlap).map(({ i }) => i);
    if (!idx.length) continue;
    const lo = idx[0]!;
    const hi = idx[idx.length - 1]!;
    let i = lo;
    while (i <= hi) {
      let best = 0;
      let bestJ = -1;
      for (let j = i + 1; j <= Math.min(hi, i + maxGap); j++) {
        let k = 0;
        while (j + k <= hi && words[i + k]!.w === words[j + k]!.w && i + k < j) k++;
        if (k > best) {
          best = k;
          bestJ = j;
        }
      }
      const run = best >= minWords ? words.slice(i, i + best) : [];
      if (run.length && new Set(run.map((r) => r.w)).size >= 2 && words[i]!.t < join + overlap + 1 && words[bestJ]!.t >= join - 1 && bestJ - (i + best) <= maxBetween) {
        issues.push({ join, ngram: run.map((r) => r.w).join(" "), words: best, at: [words[i]!.t, words[bestJ]!.t] });
        i += best;
      } else i++;
    }
  }
  return issues;
}

export interface GapIssue {
  start: number;
  end: number;
  /** Seconds in the gap that ffmpeg did not call silent. */
  audible: number;
  /** Distance to the nearest join, seconds (the gap overlapping a join is 0). */
  nearJoin: number;
}

const overlapLen = (a0: number, a1: number, b0: number, b1: number) => Math.max(0, Math.min(a1, b1) - Math.max(a0, b0));

/**
 * Stretches longer than `minGap` seconds with no transcript line that nonetheless carry audible
 * energy (outside ffmpeg silencedetect's silences). Needs the audio's silences and length.
 * Caveats: music, a room tone above -35 dB, or a speaker too far from the microphone for the
 * model all show up as "audible, no line" without being a join fault, which is why each gap
 * reports its distance to the nearest join; and models that return one line per 30 s chunk
 * have coarse timings, so the check is only meaningful with timestamped output.
 */
export function emptyGaps(lines: Line[], silences: Silence[], total: number, joins: number[], minGap = 10, minAudible = 3): GapIssue[] {
  const sorted = [...lines].sort((a, b) => a.start - b.start);
  const covered: Array<[number, number]> = [];
  for (const l of sorted) {
    const last = covered[covered.length - 1];
    if (last && l.start <= last[1]) last[1] = Math.max(last[1], l.end);
    else covered.push([l.start, Math.max(l.start, l.end)]);
  }
  const gaps: Array<[number, number]> = [];
  let t = 0;
  for (const [s, e] of covered) {
    if (s - t > minGap) gaps.push([t, s]);
    t = Math.max(t, e);
  }
  if (total - t > minGap) gaps.push([t, total]);
  const out: GapIssue[] = [];
  for (const [g0, g1] of gaps) {
    let quiet = 0;
    for (const s of silences) quiet += overlapLen(g0, g1, s.start, s.end);
    const audible = g1 - g0 - quiet;
    if (audible < minAudible) continue;
    const near = joins.length ? Math.min(...joins.map((j) => (j >= g0 && j <= g1 ? 0 : Math.min(Math.abs(j - g0), Math.abs(j - g1))))) : Infinity;
    out.push({ start: g0, end: g1, audible, nearJoin: near });
  }
  return out;
}

// ---------------------------------------------------------------- report

export interface FileResult {
  name: string;
  audioSeconds: number;
  wallSeconds: number;
  costUsd: number | null;
  model: string | null;
  language: string | null;
  chunks: number;
  lines: number;
  words: number;
  werRef: ErrorRate | null;
  cerRef: ErrorRate | null;
  werLocal: ErrorRate | null;
  /** Local Whisper's own WER against the reference, when both exist. */
  werLocalVsRef: ErrorRate | null;
  repeats: RepeatIssue[];
  gaps: GapIssue[];
  /** Cloud run A vs run B at different chunk sizes. */
  selfConsistency: { chunkA: number; chunkB: number; wer: ErrorRate; costB: number | null } | null;
  error?: string;
}

export interface Criteria {
  minFiles: number;
  minMinutes: number;
  maxMinutes: number;
  /** Allowed WER excess over local Whisper vs the same reference (absolute, e.g. 0.05). */
  werTolerance: number;
  /** Cloud-vs-local disagreement accepted when there is no human reference. */
  localDisagreement: number;
  /** Self-consistency WER above which join damage is suspected. */
  consistencyMax: number;
}

export const DEFAULT_CRITERIA: Criteria = { minFiles: 10, minMinutes: 30, maxMinutes: 60, werTolerance: 0.05, localDisagreement: 0.15, consistencyMax: 0.05 };

export type Verdict = "PASS" | "FAIL" | "INCONCLUSIVE";
export interface Judgement {
  criterion: string;
  verdict: Verdict;
  reason: string;
}

const pct = (x: number | null | undefined, d = 1) => (x == null ? "n/a" : `${(x * 100).toFixed(d)}%`);
const usd = (x: number | null | undefined, d = 4) => (x == null ? "n/a" : `$${x.toFixed(d)}`);
const mmss = (s: number) => `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, "0")}`;
export const perHour = (cost: number | null, seconds: number) => (cost == null || seconds <= 0 ? null : (cost / seconds) * 3600);

/** Verdicts against the ADR's win condition. INCONCLUSIVE whenever the data cannot decide. */
export function judge(results: FileResult[], c: Criteria = DEFAULT_CRITERIA): Judgement[] {
  const ok = results.filter((r) => !r.error);
  const failed = results.length - ok.length;
  const inRange = ok.filter((r) => r.audioSeconds >= c.minMinutes * 60 && r.audioSeconds <= c.maxMinutes * 60);
  const out: Judgement[] = [];

  out.push(
    inRange.length >= c.minFiles && failed === 0
      ? { criterion: `${c.minFiles} real ${c.minMinutes}-${c.maxMinutes} minute meetings`, verdict: "PASS", reason: `${inRange.length} files in range, no failed jobs` }
      : {
          criterion: `${c.minFiles} real ${c.minMinutes}-${c.maxMinutes} minute meetings`,
          verdict: failed ? "FAIL" : "INCONCLUSIVE",
          reason: failed ? `${failed} job(s) failed` : `only ${inRange.length} of ${ok.length} files are ${c.minMinutes}-${c.maxMinutes} minutes (need ${c.minFiles}); whether they are real meetings is the operator's claim, not checked`,
        },
  );

  const costed = ok.filter((r) => r.costUsd != null);
  const total = costed.reduce((a, r) => a + r.costUsd!, 0);
  const hours = costed.reduce((a, r) => a + r.audioSeconds, 0) / 3600;
  out.push(
    ok.length && costed.length === ok.length
      ? { criterion: "Cost per audio hour logged", verdict: "PASS", reason: `all ${ok.length} jobs have a cost; ${usd(total / hours, 3)} per audio hour overall (transcription plus outcome). The ADR sets no ceiling: compare with the plan price` }
      : { criterion: "Cost per audio hour logged", verdict: "INCONCLUSIVE", reason: `${costed.length} of ${ok.length} jobs have a cost (set DATABASE_URL or --log)` },
  );

  const withRef = ok.filter((r) => r.werRef && r.werLocalVsRef);
  const withLocal = ok.filter((r) => r.werLocal);
  if (withRef.length) {
    const worst = Math.max(...withRef.map((r) => r.werRef!.rate - r.werLocalVsRef!.rate));
    out.push({
      criterion: "Accuracy close to local Whisper",
      verdict: worst <= c.werTolerance && withRef.length >= Math.min(c.minFiles, ok.length) ? "PASS" : worst > c.werTolerance ? "FAIL" : "INCONCLUSIVE",
      reason: `on ${withRef.length} file(s) with a human reference and a local transcript, the worst cloud WER excess over local is ${(worst * 100).toFixed(1)} points (tolerance ${(c.werTolerance * 100).toFixed(0)})${withRef.length < c.minFiles ? `; fewer than ${c.minFiles} files` : ""}`,
    });
  } else if (withLocal.length) {
    const worst = Math.max(...withLocal.map((r) => r.werLocal!.rate));
    out.push({
      criterion: "Accuracy close to local Whisper",
      verdict: worst <= c.localDisagreement && withLocal.length >= c.minFiles ? "PASS" : "INCONCLUSIVE",
      reason: `no human reference, so only disagreement with local Whisper is known (worst ${pct(worst)}, limit ${pct(c.localDisagreement, 0)}); disagreement does not say which side is right, so this never FAILs`,
    });
  } else {
    out.push({ criterion: "Accuracy close to local Whisper", verdict: "INCONCLUSIVE", reason: "no reference transcript and no local transcript supplied (name.txt/.srt/.vtt, or --local-json)" });
  }

  const repeats = ok.reduce((a, r) => a + r.repeats.length, 0);
  const gapsAtJoin = ok.reduce((a, r) => a + r.gaps.filter((g) => g.nearJoin <= 5).length, 0);
  const cons = ok.filter((r) => r.selfConsistency);
  const consMax = cons.length ? Math.max(...cons.map((r) => r.selfConsistency!.wer.rate)) : null;
  let verdict: Verdict;
  let reason: string;
  if (repeats > 0 || gapsAtJoin > 0 || (consMax !== null && consMax > c.consistencyMax)) {
    verdict = "FAIL";
    reason = `${repeats} repeated run(s) at joins, ${gapsAtJoin} empty audible gap(s) within 5 s of a join${consMax !== null ? `, worst self-consistency WER ${pct(consMax)} (limit ${pct(c.consistencyMax, 0)})` : ""}`;
  } else if (inRange.length >= c.minFiles && cons.length >= inRange.length) {
    verdict = "PASS";
    reason = `0 repeated runs, 0 gaps at joins, worst self-consistency WER ${pct(consMax)} over ${cons.length} files`;
  } else {
    verdict = "INCONCLUSIVE";
    reason = `0 repeated runs and 0 gaps at joins so far, but ${cons.length ? "" : "no self-consistency run, and "}${inRange.length} of the required ${c.minFiles} in-range files; a dropped word at a join is only visible against a reference or a second chunking`;
  }
  out.push({ criterion: "No dropped or repeated words at chunk joins", verdict, reason });
  return out;
}

export interface ReportMeta {
  date: string;
  serviceUrl: string;
  chunkSeconds: number;
  overlapSeconds: number;
  chunkSecondsB?: number;
  synthetic?: boolean;
}

export function renderReport(results: FileResult[], meta: ReportMeta, c: Criteria = DEFAULT_CRITERIA): string {
  const L: string[] = [];
  L.push(`# Skjald Cloud evaluation ${meta.date}`, "");
  if (meta.synthetic) L.push("> **Synthetic audio (text to speech), not real meetings.** Clean, single speaker, no overlap or noise: every number here is a best case.", "");
  L.push(`Service ${meta.serviceUrl}; chunk ${meta.chunkSeconds} s, overlap ${meta.overlapSeconds} s${meta.chunkSecondsB ? `; second run at ${meta.chunkSecondsB} s` : ""}. ${results.length} file(s).`, "");
  L.push("## Per file", "");
  L.push("| File | Duration | Wall | RTF | Cost | $/audio h | WER vs ref | WER vs local | Join repeats | Gaps >10 s (at join) | Self-consistency WER | Chunks | Language / model |");
  L.push("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
  for (const r of results) {
    if (r.error) {
      L.push(`| ${r.name} | ${mmss(r.audioSeconds)} | | | | | | | | | | | FAILED: ${r.error.replace(/\|/g, "/")} |`);
      continue;
    }
    L.push(
      `| ${r.name} | ${mmss(r.audioSeconds)} | ${mmss(r.wallSeconds)} | ${(r.wallSeconds / r.audioSeconds).toFixed(3)} | ${usd(r.costUsd)} | ${usd(perHour(r.costUsd, r.audioSeconds), 3)} | ${pct(r.werRef?.rate)} | ${pct(r.werLocal?.rate)} | ${r.repeats.length} | ${r.gaps.length} (${r.gaps.filter((g) => g.nearJoin <= 5).length}) | ${r.selfConsistency ? pct(r.selfConsistency.wer.rate, 2) : "n/a"} | ${r.chunks} | ${r.language ?? "?"} / ${r.model ?? "?"} |`,
    );
  }
  L.push("", "RTF = wall-clock seconds per audio second (upload, transcription, outcome). WER normalisation: lower case, punctuation and apostrophes dropped; numbers, compounds, fillers and spelling variants are NOT reconciled. Lower is better.", "");

  const detail = results.filter((r) => !r.error && (r.repeats.length || r.gaps.length || r.werRef || r.werLocal));
  if (detail.length) {
    L.push("## Detail", "");
    for (const r of detail) {
      L.push(`### ${r.name}`, "");
      if (r.werRef) L.push(`- vs reference: WER ${pct(r.werRef.rate, 2)} (${r.werRef.subs} substituted, ${r.werRef.ins} inserted, ${r.werRef.del} deleted of ${r.werRef.refLength} words)${r.cerRef ? `; CER ${pct(r.cerRef.rate, 2)}` : ""}${r.werLocalVsRef ? `; local Whisper vs the same reference ${pct(r.werLocalVsRef.rate, 2)}` : ""}`);
      if (r.werLocal) L.push(`- vs local transcript: ${pct(r.werLocal.rate, 2)} (${r.werLocal.subs} substituted, ${r.werLocal.ins} inserted by cloud, ${r.werLocal.del} missing from cloud of ${r.werLocal.refLength} local words)`);
      if (r.selfConsistency) L.push(`- self-consistency, chunk ${r.selfConsistency.chunkA} s vs ${r.selfConsistency.chunkB} s: ${pct(r.selfConsistency.wer.rate, 2)} (${r.selfConsistency.wer.distance} edits of ${r.selfConsistency.wer.refLength} words). Includes ordinary model variation, so it is an upper bound on join damage.`);
      for (const x of r.repeats) L.push(`- REPEAT at join ${mmss(x.join)}: "${x.ngram}" (${x.words} words, at ${x.at[0].toFixed(1)} s and ${x.at[1].toFixed(1)} s)`);
      for (const g of r.gaps) L.push(`- GAP ${mmss(g.start)}-${mmss(g.end)} (${(g.end - g.start).toFixed(0)} s, ${g.audible.toFixed(0)} s audible), ${g.nearJoin <= 5 ? "AT A JOIN" : `${g.nearJoin.toFixed(0)} s from the nearest join`}`);
      L.push("");
    }
  }

  L.push("## Against the ADR's win condition", "");
  for (const j of judge(results, c)) L.push(`- **${j.verdict}** - ${j.criterion}: ${j.reason}`);
  L.push("");
  return L.join("\n");
}
