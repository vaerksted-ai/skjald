/**
 * The wording of the session view's shared pieces, kept free of React so the rules
 * can be tested on their own.
 */

/** "12:41", or "1:02:41" past an hour; empty when the moment is unknown (a note typed after the recording has t -1). */
export function formatMoment(t: number | null): string {
  if (t === null || !Number.isFinite(t) || t < 0) return '';
  const s = Math.floor(t);
  const h = Math.floor(s / 3600);
  const pad = (n: number) => String(n).padStart(2, '0');
  const rest = `${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
  return h > 0 ? `${h}:${rest}` : rest;
}

/** The disc's letter: a name's first letter, or what follows "Speaker" in a placeholder. */
export function speakerInitial(name: string, named: boolean): string {
  return named ? (name[0] ?? '').toUpperCase() : name.replace(/^Speaker\s*/, '').slice(0, 2);
}

/** "3 words corrected in this meeting.", shown under the transcript; null when no word was corrected. */
export function correctedWordsLine(count: number): string | null {
  if (!Number.isFinite(count) || count < 1) return null;
  return count === 1 ? '1 word corrected in this meeting.' : `${count} words corrected in this meeting.`;
}
