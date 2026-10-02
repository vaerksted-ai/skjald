import { describe, expect, it } from "vitest";
import { stitch } from "../src/stitch.js";
import { parseSilences, planChunks } from "../src/chunk.js";
import { parseOutcome, stamp } from "../src/outcome.js";
import { linesFromResponse } from "../src/openrouter.js";
import { parseApiKeys } from "../src/config.js";
import { describeFailure } from "../src/failure.js";

const line = (start: number, end: number, text: string) => ({ start, end, speaker: null, text });

describe("planChunks", () => {
  it("covers the audio with overlap and a short last chunk", () => {
    expect(planChunks(650, 300, 2)).toEqual([
      { offset: 0, length: 302 },
      { offset: 300, length: 302 },
      { offset: 600, length: 50 },
    ]);
  });
  it("one chunk for short audio", () => expect(planChunks(40, 300, 2)).toEqual([{ offset: 0, length: 40 }]));
});

describe("planChunks at silences", () => {
  it("cuts in a quiet gap shortly before the target, never after it", () => {
    const plan = planChunks(650, 300, 2, [{ start: 285, end: 286 }, { start: 301, end: 303 }]);
    expect(plan).toEqual([
      // Reaches only to the end of the silence (286), not 2 s into the speech after it.
      { offset: 0, length: 286 },
      { offset: 285.5, length: 302 },
      { offset: 585.5, length: 64.5 },
    ]);
  });
  it("takes the longest gap in reach and ignores ones too early", () => {
    const plan = planChunks(650, 300, 0, [{ start: 100, end: 110 }, { start: 250, end: 250.4 }, { start: 280, end: 282 }]);
    expect(plan[0]!.length).toBe(281);
  });
  it("short chunks (hviske-sized) stay within their size", () => {
    for (const w of planChunks(100, 30, 2, [{ start: 20, end: 21 }, { start: 55, end: 56 }, { start: 86, end: 87 }])) expect(w.length).toBeLessThanOrEqual(32);
  });
});

describe("parseSilences", () => {
  it("pairs starts with ends and closes a trailing silence at the end of the file", () => {
    const log = "[silencedetect @ 0x1] silence_start: 12.5\n[silencedetect @ 0x1] silence_end: 13.1 | silence_duration: 0.6\n[silencedetect @ 0x1] silence_start: 40";
    expect(parseSilences(log, 45)).toEqual([{ start: 12.5, end: 13.1 }, { start: 40, end: 45 }]);
  });
});

describe("stitch", () => {
  it("drops a line repeated in the overlap", () => {
    const out = stitch([
      { offset: 0, lines: [line(0, 4, "Hello everyone."), line(298, 301, "so we agreed on Friday.")] },
      { offset: 300, lines: [line(298.2, 301.3, "So we agreed on Friday!"), line(302, 306, "Next topic is budget.")] },
    ]);
    expect(out.map((l) => l.text)).toEqual(["Hello everyone.", "so we agreed on Friday.", "Next topic is budget."]);
  });
  it("trims a repeated head but keeps the new words", () => {
    const out = stitch([
      { offset: 0, lines: [line(296, 301, "we should ship the release")] },
      { offset: 300, lines: [line(299, 305, "ship the release on Monday morning")] },
    ]);
    expect(out.map((l) => l.text)).toEqual(["we should ship the release", "on Monday morning"]);
  });
  it("prefers the next chunk's hearing of audio that the first chunk heard cut off", () => {
    // Observed with real Whisper: the tail of chunk 1 came out as "spredslig", chunk 2 had it right.
    const out = stitch([
      { offset: 0, lines: [line(0, 26, "Lars følger op."), line(30, 31.98, "sender en spredslig opsummering til")] },
      { offset: 30, lines: [line(30, 37.8, "Jeg sender en skriftlig opsummering til hele teamet.")] },
    ]);
    expect(out.map((l) => l.text)).toEqual(["Lars følger op.", "Jeg sender en skriftlig opsummering til hele teamet."]);
  });
  it("keeps a line that starts before the join even if it runs into the overlap", () => {
    const out = stitch([
      { offset: 0, lines: [line(27, 31, "and then we closed the meeting")] },
      { offset: 30, lines: [line(35, 38, "Next week")] },
    ]);
    expect(out).toHaveLength(2);
  });
  it("keeps genuinely repeated speech outside the overlap", () => {
    const out = stitch([{ offset: 0, lines: [line(0, 2, "Yes."), line(10, 12, "Yes.")] }]);
    expect(out).toHaveLength(2);
  });
  it("orders chunks that finished out of order", () => {
    const out = stitch([
      { offset: 300, lines: [line(301, 303, "second")] },
      { offset: 0, lines: [line(1, 3, "first")] },
    ]);
    expect(out.map((l) => l.text)).toEqual(["first", "second"]);
  });
});

describe("parseOutcome", () => {
  it("reads items with moments and owners, and strips a fence", () => {
    const o = parseOutcome('```json\n{"summary":" S ","decisions":[{"t":12,"text":"Go"}],"actions":[{"t":null,"text":"Send it","owner":"Anna"},"bare string",{"text":""}]}\n```');
    expect(o.summary).toBe("S");
    expect(o.decisions).toEqual([{ t: 12, text: "Go", owner: null }]);
    expect(o.actions).toEqual([
      { t: null, text: "Send it", owner: "Anna" },
      { t: null, text: "bare string", owner: null },
    ]);
  });
  it("throws on non-JSON so the job fails visibly", () => expect(() => parseOutcome("nope")).toThrow());
  it("stamps mm:ss", () => expect(stamp(3725)).toBe("62:05"));
});

describe("linesFromResponse", () => {
  it("uses segments when present", () =>
    expect(linesFromResponse({ segments: [{ start: 0, end: 2, text: " hi " }] }, 300)).toEqual([line(0, 2, "hi")]));
  it("falls back to one line for text-only providers", () =>
    expect(linesFromResponse({ text: "hello", duration: 12 }, 300)).toEqual([line(0, 12, "hello")]));
  it("returns nothing for silence", () => expect(linesFromResponse({ text: " " }, 300)).toEqual([]));
});

describe("parseApiKeys", () => {
  it("maps key to app", () => expect(parseApiKeys("skjald:abc,other:d:e").get("d:e")).toBe("other"));
  it("rejects malformed", () => expect(() => parseApiKeys("nokey")).toThrow());
});

import { parseDuration } from "../src/chunk.js";
describe("parseDuration", () => {
  it("reads ffmpeg's Duration line", () => expect(parseDuration("  Duration: 01:02:03.50, start: 0.0")).toBeCloseTo(3723.5));
  it("is null without one", () => expect(parseDuration("Invalid data found")).toBeNull());
});

import { normalizeLanguage } from "../src/languages.js";
import { Routes } from "../src/routes.js";
import { loadConfig } from "../src/config.js";

describe("normalizeLanguage", () => {
  it("maps Whisper's names and codes to ISO 639-1", () => {
    expect(normalizeLanguage("Danish")).toBe("da");
    expect(normalizeLanguage("da-DK")).toBe("da");
    expect(normalizeLanguage("nb")).toBe("no");
    expect(normalizeLanguage("klingon!")).toBeNull();
    expect(normalizeLanguage(undefined)).toBeNull();
  });
});

describe("Routes", () => {
  const base = { DATABASE_URL: "x", OPENROUTER_API_KEY: "k", API_KEYS: "a:b" };
  const da = { da: { provider: "openai-compatible", baseUrl: "https://asr.example", model: "hviske", apiKeyEnv: "DA_KEY", chunkSeconds: 30 } };

  it("has only the default route unless configured, and then needs no detection", () => {
    const r = new Routes(loadConfig(base), {});
    expect(r.hasLanguageRoutes).toBe(false);
    expect(r.pick("da").key).toBe("default");
  });
  it("picks by language with per-route chunking, else the default", () => {
    const r = new Routes(loadConfig({ ...base, TRANSCRIBE_ROUTES: JSON.stringify(da) }), { DA_KEY: "s" });
    expect(r.hasLanguageRoutes).toBe(true);
    expect(r.pick("da")).toMatchObject({ key: "da", model: "hviske", chunkSeconds: 30, overlapSeconds: 2 });
    expect(r.pick("sv")).toMatchObject({ key: "default", chunkSeconds: 300 });
    expect(r.pick(null).key).toBe("default");
  });
  it("refuses a route whose key variable is unset, or that lacks a baseUrl", () => {
    expect(() => new Routes(loadConfig({ ...base, TRANSCRIBE_ROUTES: JSON.stringify(da) }), {})).toThrow(/DA_KEY/);
    expect(() => new Routes(loadConfig({ ...base, TRANSCRIBE_ROUTES: JSON.stringify({ da: { provider: "openai-compatible", model: "m" } }) }), {})).toThrow();
  });
});

import { addMonthsUtc, estimateSeconds, periodFor } from "../src/quota.js";
import { hashIp, hashToken, newToken } from "../src/auth.js";
import { hashTransactionId } from "../src/entitlements.js";

describe("time and cost rules", () => {
  it("adds months with day clamping", () => {
    expect(addMonthsUtc(new Date("2026-01-31T10:00:00Z"), 1).toISOString()).toBe("2026-02-28T10:00:00.000Z");
    expect(addMonthsUtc(new Date("2026-11-15T00:00:00Z"), 3).toISOString()).toBe("2027-02-15T00:00:00.000Z");
  });
  it("aligns the period to the purchase date", () => {
    const anchor = new Date("2026-01-15T08:00:00Z");
    expect(periodFor(anchor, new Date("2026-03-20T00:00:00Z"))).toEqual({ start: new Date("2026-03-15T08:00:00Z"), end: new Date("2026-04-15T08:00:00Z") });
    expect(periodFor(anchor, new Date("2026-03-15T07:59:59Z")).start).toEqual(new Date("2026-02-15T08:00:00Z"));
    expect(periodFor(anchor, new Date("2026-01-16T00:00:00Z")).start).toEqual(anchor);
  });
  it("estimates seconds from bytes", () => {
    expect(estimateSeconds(4000, { ESTIMATE_BITRATE_BPS: 32000 } as never)).toBe(1);
  });
  it("tokens and hashes", () => {
    expect(newToken()).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(newToken()).not.toBe(newToken());
    expect(hashToken("a")).toMatch(/^[0-9a-f]{64}$/);
    expect(hashIp("1.2.3.4", "s")).not.toBe(hashIp("1.2.3.4", "t"));
    expect(hashTransactionId("1")).not.toContain("1".repeat(2) + "x");
  });
});


import { devAllows } from "../src/mailer.js";
describe("devAllows", () => {
  const cfg = (o: Record<string, string>) => loadConfig({ DATABASE_URL: "x", OPENROUTER_API_KEY: "k", API_KEYS: "a:b", ...o });
  it("is open to anyone only on a developer's own machine", () => {
    expect(devAllows(cfg({ DEV_LOGIN: "1", NODE_ENV: "development" }), "x@y.z")).toBe(true);
  });
  it("is never open on a staging host without an allowlist", () => {
    expect(devAllows(cfg({ DEV_LOGIN: "1", NODE_ENV: "staging" }), "x@y.z")).toBe(false);
  });
  it("lets only the listed testers in on a staging host, case-insensitively", () => {
    const c = cfg({ DEV_LOGIN: "1", NODE_ENV: "staging", DEV_LOGIN_EMAILS: "Ann@Example.com, bo@example.com" });
    expect(devAllows(c, "ann@example.com")).toBe(true);
    expect(devAllows(c, " BO@example.com ")).toBe(true);
    expect(devAllows(c, "eve@example.com")).toBe(false);
  });
  it("is never allowed in production, list or not, and never when DEV_LOGIN is off", () => {
    expect(devAllows(cfg({ DEV_LOGIN: "1", NODE_ENV: "production", DEV_LOGIN_EMAILS: "a@b.c" }), "a@b.c")).toBe(false);
    expect(devAllows(cfg({ DEV_LOGIN: "0", NODE_ENV: "development" }), "a@b.c")).toBe(false);
  });
});

describe("describeFailure", () => {
  it("names the causes the worker records", () => {
    expect(describeFailure("audio_too_long").code).toBe("audio_too_long");
    expect(describeFailure("quota_exceeded").code).toBe("quota_exceeded");
    expect(describeFailure("The audio file has no readable duration").code).toBe("unreadable_audio");
    expect(describeFailure("instance_lost").code).toBe("interrupted");
    expect(describeFailure("audio_lost").code).toBe("interrupted");
    expect(describeFailure("The service restarted while writing").code).toBe("interrupted");
  });

  it("never passes the raw cause on", () => {
    const raw = "OpenRouter 500: {\"error\":{\"message\":\"upstream timeout for key sk-or-v1-abc\"}}";
    const { code, message } = describeFailure(raw);
    expect(code).toBe("processing_failed");
    expect(message).not.toContain("OpenRouter");
    expect(message).not.toContain("sk-or");
    expect(describeFailure(null).code).toBe("processing_failed");
    expect(describeFailure(undefined).code).toBe("processing_failed");
  });
});
