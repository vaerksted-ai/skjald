import type { ResultLine } from "./types.js";

/** A chunk's lines, with times already shifted to the whole recording's clock. */
export interface ChunkLines {
  /** Where this chunk's audio starts in the recording, in seconds. */
  offset: number;
  lines: ResultLine[];
}

/**
 * Joins chunk transcripts. First, a line that *starts* inside the next chunk's span is dropped:
 * the next chunk heard that audio from its start, with full context, whereas this chunk heard it
 * cut off at its end, and the two often disagree ("skriftlig" vs "spredslig"), which no
 * comparison of words can reconcile. Lines that start before the join are kept.
 * Chunks overlap by a couple of seconds so no word is cut at a join;
 * the price is that the overlap is heard twice. A line from a later chunk is dropped when it
 * starts inside the audio the previous chunk already covered *and* its words are already the
 * tail of what was kept. Words are compared, not times alone: Whisper's timestamps drift.
 */
export function stitch(chunks: ChunkLines[]): ResultLine[] {
  const out: ResultLine[] = [];
  const sorted = [...chunks].sort((a, b) => a.offset - b.offset);
  for (const [i, whole] of sorted.entries()) {
    const nextOffset = sorted[i + 1]?.offset;
    const chunk = nextOffset === undefined ? whole : { ...whole, lines: whole.lines.filter((l) => l.start < nextOffset) };
    const coveredUntil = out.length ? out[out.length - 1]!.end : 0;
    for (const line of chunk.lines) {
      if (line.start < coveredUntil - 0.25 && isRepeat(out, line)) continue;
      if (line.start < coveredUntil - 0.25) {
        // Overlapping but not the same words: keep the words, trim the repeated head if any.
        const trimmed = trimHead(out, line);
        if (trimmed.text.trim()) out.push(trimmed);
        continue;
      }
      out.push(line);
    }
  }
  return out;
}

const norm = (s: string) =>
  s
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s]/gu, "")
    .split(/\s+/)
    .filter(Boolean);

function tailWords(out: ResultLine[], n: number): string[] {
  const words: string[] = [];
  for (let i = out.length - 1; i >= 0 && words.length < n; i--) words.unshift(...norm(out[i]!.text));
  return words.slice(-n);
}

function isRepeat(out: ResultLine[], line: ResultLine): boolean {
  const w = norm(line.text);
  if (w.length === 0) return true;
  const tail = tailWords(out, w.length + 4).join(" ");
  return tail.includes(w.join(" "));
}

/** Drops the longest prefix of `line` that equals a suffix of what is already kept. */
function trimHead(out: ResultLine[], line: ResultLine): ResultLine {
  const words = line.text.trim().split(/\s+/);
  const kept = tailWords(out, 30);
  for (let n = Math.min(words.length, kept.length); n >= 2; n--) {
    const head = words.slice(0, n).flatMap(norm).join(" ");
    if (head && kept.slice(-norm(words.slice(0, n).join(" ")).length).join(" ") === head) {
      return { ...line, text: words.slice(n).join(" ") };
    }
  }
  return line;
}
