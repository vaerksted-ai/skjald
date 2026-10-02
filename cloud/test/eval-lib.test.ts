import { describe, expect, it } from "vitest";
import { DEFAULT_CRITERIA, cer, editDistance, emptyGaps, joinTimes, judge, normalizeWords, parseLocalJson, parseSubtitles, renderReport, repeatedAtJoins, wer, type FileResult } from "../scripts/eval/lib.js";

const line = (start: number, end: number, text: string) => ({ start, end, text });

describe("normalizeWords", () => {
  it("lower-cases, drops punctuation and apostrophes, keeps Danish letters", () => {
    expect(normalizeWords("Don't stop, Æblegrød!  e-mail 3,5")).toEqual(["dont", "stop", "æblegrød", "e", "mail", "3", "5"]);
  });
});

describe("editDistance / wer", () => {
  it("splits substitutions, insertions and deletions", () => {
    expect(editDistance(["a", "b", "c", "d"], ["a", "x", "c"])).toEqual({ distance: 2, subs: 1, ins: 0, del: 1 });
    expect(editDistance(["a"], ["a", "b", "c"])).toEqual({ distance: 2, subs: 0, ins: 2, del: 0 });
    expect(editDistance([], ["a"]).ins).toBe(1);
    expect(editDistance(["a", "b"], []).del).toBe(2);
  });
  it("is zero for identical text after normalisation", () => {
    expect(wer("Hello, world.", "hello world").rate).toBe(0);
  });
  it("one wrong word of four is 25 %", () => {
    const r = wer("the cat sat down", "the cat sit down");
    expect(r.rate).toBe(0.25);
    expect(r.subs).toBe(1);
  });
  it("can exceed 1 when the hypothesis is much longer", () => {
    expect(wer("a", "a b c").rate).toBe(2);
  });
  it("empty reference", () => {
    expect(wer("", "").rate).toBe(0);
    expect(wer("", "x").rate).toBe(1);
  });
  it("cer counts characters and refuses huge inputs", () => {
    expect(cer("abcd", "abxd")!.rate).toBe(0.25);
    expect(cer("a".repeat(50), "a", 10)).toBeNull();
  });
  it("handles a long meeting in reasonable time", () => {
    const ref = Array.from({ length: 4000 }, (_, i) => `w${i % 97}`).join(" ");
    const hyp = ref.replace("w5 ", "");
    const t = Date.now();
    expect(wer(ref, hyp).distance).toBeGreaterThan(0);
    expect(Date.now() - t).toBeLessThan(5000);
  });
});

describe("reference parsing", () => {
  it("SRT and VTT", () => {
    const srt = "1\n00:00:01,000 --> 00:00:03,500\nHello <i>there</i>\n\n2\n00:01:00,000 --> 00:01:02,000\nSecond\nline\n";
    expect(parseSubtitles(srt)).toEqual([line(1, 3.5, "Hello there"), line(60, 62, "Second line")]);
    const vtt = "WEBVTT\n\nNOTE x\n\n00:00:01.000 --> 00:00:02.000 align:start\nHi\n";
    expect(parseSubtitles(vtt)).toEqual([line(1, 2, "Hi")]);
  });
  it("the app's transcripts.json, ordered by sequence_id", () => {
    const j = JSON.stringify({ version: "1.0", segments: [{ text: "two", audio_start_time: 5, audio_end_time: 6, sequence_id: 1 }, { text: "one", audio_start_time: 0, audio_end_time: 1, sequence_id: 0 }, { text: " ", sequence_id: 2 }] });
    expect(parseLocalJson(j).map((l) => l.text)).toEqual(["one", "two"]);
    expect(() => parseLocalJson("{}")).toThrow();
  });
});

describe("repeatedAtJoins", () => {
  const join = 300;
  it("finds an unmerged overlap", () => {
    const lines = [line(290, 300, "we agreed to move the launch to may"), line(299, 305, "move the launch to may because of the audit")];
    const r = repeatedAtJoins(lines, [join]);
    expect(r).toHaveLength(1);
    expect(r[0]!.ngram).toBe("move the launch to may");
  });
  it("a clean join has none", () => {
    const lines = [line(290, 300, "we agreed to move the launch to may"), line(300, 306, "because of the audit and the budget")];
    expect(repeatedAtJoins(lines, [join])).toEqual([]);
  });
  it("ignores the same phrase said again a few seconds later in a different sentence", () => {
    const lines = [line(280, 292, "we expect savings in order to save at least fourteen percent"), line(300, 312, "later they discussed the schedule for the renovation and then said in order to save at least fourteen percent again")];
    expect(repeatedAtJoins(lines, [join])).toEqual([]);
  });
  it("ignores repeats far from a join and single-word stutters", () => {
    expect(repeatedAtJoins([line(10, 20, "one two three four one two three four")], [join])).toEqual([]);
    expect(repeatedAtJoins([line(295, 305, "ja ja ja ja ja ja")], [join])).toEqual([]);
  });
});

describe("emptyGaps", () => {
  it("flags a silent-looking transcript over audible audio, and not over real silence", () => {
    const lines = [line(0, 20, "x"), line(60, 70, "y")];
    // 20..60 gap: silent 20..45 -> 15 s audible; 
    const g = emptyGaps(lines, [{ start: 20, end: 45 }], 70, [50]);
    expect(g).toHaveLength(1);
    expect(g[0]).toMatchObject({ start: 20, end: 60, audible: 15, nearJoin: 0 });
    expect(emptyGaps(lines, [{ start: 20, end: 60 }], 70, [])).toEqual([]);
  });
  it("counts a missing tail and distance to the nearest join", () => {
    const g = emptyGaps([line(0, 10, "x"), line(100, 101, "z")], [], 101, [5]);
    expect(g).toEqual([{ start: 10, end: 100, audible: 90, nearJoin: 5 }]);
  });
  it("short gaps are normal", () => expect(emptyGaps([line(0, 10, "a"), line(15, 20, "b")], [], 20, [])).toEqual([]));
});

describe("joinTimes", () => {
  it("is every chunk start after the first", () => expect(joinTimes([{ offset: 0 }, { offset: 285 }, { offset: 580 }])).toEqual([285, 580]));
});

const result = (over: Partial<FileResult> = {}): FileResult => ({
  name: "a.m4a", audioSeconds: 2400, wallSeconds: 300, costUsd: 0.05, model: "m", language: "da", chunks: 9, lines: 100, words: 5000,
  werRef: null, cerRef: null, werLocal: null, werLocalVsRef: null, repeats: [], gaps: [], selfConsistency: null, ...over,
});

describe("judge / renderReport", () => {
  it("is INCONCLUSIVE with one clean synthetic-like file, never PASS", () => {
    const j = judge([result()]);
    expect(j.find((x) => x.criterion.startsWith("10 real"))!.verdict).toBe("INCONCLUSIVE");
    expect(j.find((x) => x.criterion.startsWith("Cost"))!.verdict).toBe("PASS");
    expect(j.find((x) => x.criterion.startsWith("Accuracy"))!.verdict).toBe("INCONCLUSIVE");
    expect(j.find((x) => x.criterion.startsWith("No dropped"))!.verdict).toBe("INCONCLUSIVE");
  });
  it("FAILs on a repeat at a join", () => {
    const j = judge([result({ repeats: [{ join: 300, ngram: "a b c", words: 3, at: [299, 301] }] })]);
    expect(j.at(-1)!.verdict).toBe("FAIL");
  });
  it("PASSes everything with ten good files", () => {
    const wer1 = { distance: 5, subs: 5, ins: 0, del: 0, rate: 0.05, refLength: 100 };
    const sc = { chunkA: 300, chunkB: 180, wer: { ...wer1, rate: 0.02 }, costB: 0.05 };
    const rs = Array.from({ length: 10 }, () => result({ werRef: wer1, werLocalVsRef: { ...wer1, rate: 0.04 }, selfConsistency: sc }));
    expect(judge(rs).map((x) => x.verdict)).toEqual(["PASS", "PASS", "PASS", "PASS"]);
  });
  it("FAILs accuracy when cloud is much worse than local against the same reference", () => {
    const mk = (rate: number) => ({ distance: 0, subs: 0, ins: 0, del: 0, rate, refLength: 100 });
    const j = judge([result({ werRef: mk(0.2), werLocalVsRef: mk(0.08) })]);
    expect(j.find((x) => x.criterion.startsWith("Accuracy"))!.verdict).toBe("FAIL");
  });
  it("renders a table and the verdict lines", () => {
    const md = renderReport([result(), result({ name: "bad.wav", error: "boom" })], { date: "2026-10-01", serviceUrl: "http://x", chunkSeconds: 300, overlapSeconds: 2, synthetic: true }, DEFAULT_CRITERIA);
    expect(md).toContain("| a.m4a | 40:00 | 5:00 | 0.125 | $0.0500 | $0.075 |");
    expect(md).toContain("FAILED: boom");
    expect(md).toContain("Synthetic audio");
    expect(md).toMatch(/\*\*(PASS|FAIL|INCONCLUSIVE)\*\* - Cost/);
  });
});
