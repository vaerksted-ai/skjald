import type { ResultLine } from "./types.js";

/**
 * What a speech model writes when it hears nothing, and what to do with it. The same rules as the app's own
 * cleanup (skjald-core/src/whisper/text.rs), so a meeting reads the same on the device and in Cloud.
 */

/** A stock phrase and how many other words the line may hold and still be only that phrase. A subtitle credit
 * carries a name after it, so it gets more room than a sign-off or a sound label. */
const STOCK: Array<[string, number]> = [
  ["thank you for watching", 2],
  ["thanks for watching", 2],
  ["like and subscribe", 2],
  ["music playing", 2],
  ["applause", 2],
  ["laughter", 2],
  ["um um um", 2],
  ["uh uh uh", 2],
  ["ah ah ah", 2],
  ["danske tekster af", 6],
  ["tak fordi du lyttede med", 2],
  ["tak fordi i lyttede med", 2],
  ["tak fordi du så med", 2],
  ["tak fordi i så med", 2],
  ["amara.org", 6],
];

const words = (s: string): string[] => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);

/** True when the line is (nearly) only a stock phrase. A real sentence that holds one is speech and stays. */
export function isStockPhrase(text: string): boolean {
  const lower = text.toLowerCase();
  for (const [phrase, extra] of STOCK) {
    if (lower.includes(phrase) && words(lower.split(phrase).join(" ")).length <= extra) return true;
  }
  const unique = new Set(text);
  return unique.size <= 3 && text.length > 10;
}

/** True when one word fills the line: a loop, not speech. Needs four words, as the app's rule does. */
export function isRepeatLoop(text: string): boolean {
  const w = words(text);
  if (w.length < 4) return false;
  const counts = new Map<string, number>();
  for (const x of w) counts.set(x, (counts.get(x) ?? 0) + 1);
  let repeated = 0;
  for (const n of counts.values()) if (n > 1) repeated += n - 1;
  return repeated / w.length > 0.7;
}

/**
 * True when the line is only the hint list read back: three or more of the vocabulary's own terms, next to each
 * other and in the order they were sent. A model does this when it hears nothing. Two terms are not enough, a person can say a
 * full name on its own.
 */
export function isVocabularyEcho(text: string, vocabulary: string[]): boolean {
  const terms = vocabulary.map((t) => words(t).join(" ")).filter(Boolean);
  if (terms.length < 3) return false;
  const spoken = words(text).join(" ");
  if (!spoken) return false;
  for (let start = 0; start < terms.length; start++) {
    let run = "";
    for (let n = 0; start + n < terms.length; n++) {
      run = run ? `${run} ${terms[start + n]}` : terms[start + n]!;
      if (n >= 2 && run === spoken) return true;
      if (run.length >= spoken.length) break;
    }
  }
  return false;
}

/** Lines a model made up from silence or noise are dropped; nothing else is touched. */
export function cleanLines(lines: ResultLine[], vocabulary: string[]): ResultLine[] {
  return lines.filter((l) => !isStockPhrase(l.text) && !isRepeatLoop(l.text) && !isVocabularyEcho(l.text, vocabulary));
}
