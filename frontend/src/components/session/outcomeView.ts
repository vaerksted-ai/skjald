import { format } from 'date-fns';
import type { SessionLine, SessionView } from '@/services/sessionService';
import { isFlagged } from './lineCorrection';
import { formatMoment } from './sessionFormat';

/**
 * The Outcome tab's wording and small rules (design handoff v5, "Outcome"), kept
 * free of React so they can be tested on their own.
 */

/** "Monday 27 September · 52 min"; the length is left out when it is not known. */
export function outcomeWhen(startedAt: string, duration: number | null): string {
  const day = format(new Date(startedAt), 'EEEE d MMMM');
  return duration && duration > 0 ? `${day} · ${Math.max(1, Math.round(duration / 60))} min` : day;
}

/** The one word the engine was least sure of, and the line it stands in. */
export interface Doubt {
  lineId: string;
  t: number | null;
  word: string;
  text: string;
}

/**
 * The lowest-confidence uncorrected line that names the word it doubted, for the
 * inline "did you mean" card. Ties go to the earlier line.
 */
export function pickDoubt(lines: readonly SessionLine[]): Doubt | null {
  let best: SessionLine | null = null;
  for (const line of lines) {
    if (!isFlagged(line) || !line.uncertainWord?.trim()) continue;
    const score = line.confidence ?? Number.POSITIVE_INFINITY;
    const bestScore = best ? (best.confidence ?? Number.POSITIVE_INFINITY) : Number.POSITIVE_INFINITY;
    if (!best || score < bestScore) best = line;
  }
  if (!best?.uncertainWord) return null;
  return { lineId: best.id, t: best.t, word: best.uncertainWord.trim(), text: best.text };
}

/** A capitalised word in the middle of a line reads as a name; anything else is "a word". */
export function looksLikeName(word: string, lineText: string): boolean {
  if (!/^\p{Lu}/u.test(word)) return false;
  return !lineText.trimStart().toLowerCase().startsWith(word.toLowerCase());
}

/** "One name I was not sure about at 33:08. Did you mean" (the options follow). */
export function doubtPrompt(doubt: Doubt): string {
  const kind = looksLikeName(doubt.word, doubt.text) ? 'name' : 'word';
  const at = doubt.t !== null && doubt.t >= 0 ? ` at ${formatMoment(doubt.t)}` : '';
  return `One ${kind} I was not sure about${at}. Did you mean`;
}

/** Every uncorrected line that doubted the same word, so one choice fixes the meeting. */
export function linesToFix(lines: readonly SessionLine[], word: string): SessionLine[] {
  const wanted = word.trim().toLowerCase();
  return lines.filter((l) => isFlagged(l) && l.uncertainWord?.trim().toLowerCase() === wanted);
}

/** What the card says after a choice. It holds: every doubting line was changed and the word went to Vocabulary. */
export function fixedConfirmation(choice: string): string {
  return `Fixed. It is ${choice} everywhere now, and I will remember it.`;
}

/** "42%". */
export function shareLabel(share: number): string {
  return `${Math.round(Math.min(1, Math.max(0, share)) * 100)}%`;
}

/**
 * "18 min · 41%": how long someone spoke, from their share of the talk and the meeting's length.
 * Under a minute reads "<1 min"; without a length it is the share alone.
 */
export function talkLabel(share: number, duration: number | null): string {
  const percent = shareLabel(share);
  if (!duration || duration <= 0) return percent;
  const minutes = (Math.min(1, Math.max(0, share)) * duration) / 60;
  return `${minutes < 1 ? '<1' : Math.round(minutes)} min · ${percent}`;
}

/** The dot colour on a "Who spoke" chip, by talk order: pink, cyan, then the sunset gradient. */
export const VOICE_TONES = ['bg-pink', 'bg-[#7A4BFF]', 'bg-cyan'] as const;
export function voiceTone(index: number): (typeof VOICE_TONES)[number] {
  return VOICE_TONES[index % VOICE_TONES.length];
}

/** The outcome as plain text, for Copy: title, date line, lede, Decided, To do. */
export function outcomeText(session: SessionView, done: readonly number[] = []): string {
  const { outcome } = session;
  const parts: string[] = [session.title, outcomeWhen(session.startedAt, session.duration)];
  if (outcome.sections?.length) {
    // Topic groups keep their shape: a heading, then its bullets.
    for (const g of outcome.sections) parts.push('', ...(g.heading ? [g.heading] : []), ...g.items.map((i) => `- ${i.text}`));
  } else if (outcome.summary.trim()) {
    parts.push('', outcome.summary.trim());
  }
  if (outcome.decisions.length > 0) {
    parts.push('', 'Decided', ...outcome.decisions.map((d) => `- ${d.text}`));
  }
  if (outcome.actions.length > 0) {
    parts.push('', 'To do', ...outcome.actions.map((a, i) => `- [${done.includes(i) ? 'x' : ' '}] ${a.text}${a.owner ? ` · ${a.owner}` : ''}`));
  }
  return parts.join('\n');
}

/** Calendar first names not already given to a voice in this session, at most three: the rename dialog's suggestions. */
export function freeGuesses(voices: readonly { name: string; named: boolean }[], guesses: readonly string[]): string[] {
  const taken = voices.filter((v) => v.named).map((v) => v.name.toLowerCase());
  return guesses.filter((g) => !taken.includes(g.toLowerCase())).slice(0, 3);
}
