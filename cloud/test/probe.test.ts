import { describe, expect, it } from "vitest";
import { execFileSync } from "node:child_process";
import { mkdtemp, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { parseDecodedSeconds, probeSeconds } from "../src/chunk.js";

describe("parseDecodedSeconds", () => {
  it("takes the last progress time", () => {
    expect(parseDecodedSeconds("size=N/A time=00:00:01.00 bitrate=N/A\nsize=N/A time=00:01:02.50 bitrate=N/A")).toBeCloseTo(62.5);
  });
  it("is null without one", () => expect(parseDecodedSeconds("Invalid data found")).toBeNull());
});

describe("probeSeconds", () => {
  it("measures a streamed WebM, which has no duration in its header (what a browser's MediaRecorder writes)", async () => {
    // Writing to a pipe stops ffmpeg from seeking back to fill in the duration, as in a browser.
    const webm = execFileSync("ffmpeg", ["-v", "error", "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-c:a", "libopus", "-f", "webm", "pipe:1"], { maxBuffer: 1 << 24 });
    const file = path.join(await mkdtemp(path.join(os.tmpdir(), "skjald-probe-")), "recording.webm");
    await writeFile(file, webm);
    expect(await probeSeconds(file)).toBeCloseTo(3, 0);
  });
});
