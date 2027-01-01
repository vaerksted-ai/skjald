import { spawn } from "node:child_process";
import { mkdir, readdir } from "node:fs/promises";
import path from "node:path";

function run(cmd: string, args: string[]): Promise<string> {
  return new Promise((resolve, reject) => {
    const p = spawn(cmd, args);
    let out = "";
    let err = "";
    p.stdout.on("data", (d) => (out += d));
    p.stderr.on("data", (d) => (err += d));
    p.on("error", reject);
    p.on("close", (code) => (code === 0 ? resolve(out) : reject(new Error(`${cmd} exited ${code}: ${err.slice(-2000)}`))));
  });
}

/** Parses "Duration: 00:01:10.02" from `ffmpeg -i` output. Only ffmpeg is needed, not ffprobe. */
export function parseDuration(stderr: string): number | null {
  const m = /Duration:\s*(\d+):(\d+):(\d+(?:\.\d+)?)/.exec(stderr);
  return m ? Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3]) : null;
}

/** The last "time=00:01:10.02" ffmpeg printed while decoding: how far it got, i.e. the real length. */
export function parseDecodedSeconds(stderr: string): number | null {
  const all = [...stderr.matchAll(/time=(\d+):(\d+):(\d+(?:\.\d+)?)/g)];
  const m = all[all.length - 1];
  return m ? Number(m[1]) * 3600 + Number(m[2]) * 60 + Number(m[3]) : null;
}

export async function probeSeconds(file: string): Promise<number> {
  // `ffmpeg -i` with no output exits 1 but still prints the container's duration.
  const err = await run("ffmpeg", ["-hide_banner", "-i", file]).then(() => "", (e: Error) => e.message);
  const n = parseDuration(err);
  if (n !== null && n > 0) return n;
  // A browser's MediaRecorder writes WebM as a stream, with no duration in the header ("Duration: N/A"). Decode once to count it.
  const decoded = await new Promise<string>((resolve) => {
    const p = spawn("ffmpeg", ["-hide_banner", "-i", file, "-vn", "-f", "null", "-"]);
    let log = "";
    p.stderr.on("data", (d) => (log += d));
    p.on("error", () => resolve(""));
    p.on("close", () => resolve(log));
  });
  const d = parseDecodedSeconds(decoded.replace(/\r/g, "\n"));
  if (d === null || d <= 0) throw new Error("The audio file has no readable duration");
  return d;
}

export interface Chunk {
  file: string;
  /** This chunk's real length in seconds (the last one is shorter). */
  length: number;
  /** Start in the recording, seconds. */
  offset: number;
}

export interface Silence {
  start: number;
  end: number;
}

/** Parses ffmpeg's silencedetect log. A silence that runs to the end of the file has no end line. */
export function parseSilences(stderr: string, total: number): Silence[] {
  const out: Silence[] = [];
  let open: number | null = null;
  for (const line of stderr.split("\n")) {
    const s = /silence_start:\s*(-?[\d.]+)/.exec(line);
    if (s) open = Math.max(0, Number(s[1]));
    const e = /silence_end:\s*([\d.]+)/.exec(line);
    if (e && open !== null) {
      out.push({ start: open, end: Number(e[1]) });
      open = null;
    }
  }
  if (open !== null) out.push({ start: open, end: total });
  return out;
}

/** Quiet gaps in the audio, found in one pass over the file. */
export async function detectSilences(input: string, total: number): Promise<Silence[]> {
  return new Promise((resolve, reject) => {
    const p = spawn("ffmpeg", ["-hide_banner", "-nostats", "-i", input, "-vn", "-af", "silencedetect=noise=-35dB:d=0.35", "-f", "null", "-"]);
    let err = "";
    p.stderr.on("data", (d) => (err += d));
    p.on("error", reject);
    p.on("close", (code) => (code === 0 ? resolve(parseSilences(err, total)) : reject(new Error(`silence detection exited ${code}`))));
  });
}

/**
 * Plans [offset, length] windows of up to `chunk` seconds, each reaching `overlap` seconds into
 * the next. A cut in the middle of a sentence makes both chunks transcribe it, differently, so
 * each cut goes in the longest silence found in the last 20% (at most 30 s) before the target
 * length. Never later than the target: some models cannot take more than `chunk`. With no
 * silence to use, the cut falls on the target, as it did before silences were looked for.
 */
export function planChunks(total: number, chunk: number, overlap: number, silences: Silence[] = []): Array<{ offset: number; length: number }> {
  const radius = Math.min(30, chunk * 0.2);
  const plan: Array<{ offset: number; length: number }> = [];
  let offset = 0;
  while (offset < total - 0.01) {
    const target = offset + chunk;
    if (target >= total) {
      plan.push({ offset, length: total - offset });
      break;
    }
    let cut = target;
    // How far past the cut this chunk may reach. In a silence only to the silence's end:
    // reaching into the speech that follows makes this chunk hear the start of the next
    // sentence truncated (and mis-heard), which the next chunk then repeats in full.
    let reach = overlap;
    let longest = 0;
    for (const s of silences) {
      const mid = (s.start + s.end) / 2;
      if (mid > target - radius && mid <= target && mid > offset + chunk / 2 && s.end - s.start >= longest) {
        longest = s.end - s.start;
        cut = mid;
        reach = Math.min(overlap, s.end - mid);
      }
    }
    plan.push({ offset, length: Math.min(cut - offset + reach, total - offset) });
    offset = cut;
  }
  return plan;
}

/**
 * Re-encodes to 16 kHz mono MP3 (~32 kbps: a 5 minute chunk is about 1.2 MB, far under the
 * 25 MB multipart cap) and cuts it into overlapping chunks. Re-encoding per window, not
 * `-c copy`, so cuts are sample accurate.
 */
export async function chunkAudio(input: string, dir: string, chunk: number, overlap: number, known?: number): Promise<{ seconds: number; chunks: Chunk[] }> {
  await mkdir(dir, { recursive: true });
  const seconds = known ?? (await probeSeconds(input));
  const chunks: Chunk[] = [];
  // Only worth a pass over the whole file when there is more than one chunk to cut.
  const silences = seconds > chunk ? await detectSilences(input, seconds).catch(() => []) : [];
  for (const [i, w] of planChunks(seconds, chunk, overlap, silences).entries()) {
    const file = path.join(dir, `chunk-${String(i).padStart(4, "0")}.mp3`);
    await run("ffmpeg", ["-y", "-v", "error", "-ss", String(w.offset), "-t", String(w.length), "-i", input, "-vn", "-ac", "1", "-ar", "16000", "-b:a", "32k", file]);
    chunks.push({ file, offset: w.offset, length: w.length });
  }
  return { seconds, chunks };
}

export async function listChunks(dir: string): Promise<string[]> {
  return (await readdir(dir)).filter((f) => f.endsWith(".mp3")).sort();
}

/** A short clip for language detection, taken a minute in when the audio is long enough: the first seconds of a meeting are often a greeting in the wrong language. */
export async function clipAudio(input: string, file: string, total: number, seconds = 30): Promise<{ file: string; length: number }> {
  const offset = total > 120 ? 60 : 0;
  const length = Math.min(seconds, total - offset);
  await run("ffmpeg", ["-y", "-v", "error", "-ss", String(offset), "-t", String(length), "-i", input, "-vn", "-ac", "1", "-ar", "16000", "-b:a", "32k", file]);
  return { file, length };
}
