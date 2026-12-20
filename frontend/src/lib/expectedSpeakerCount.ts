/**
 * The "how many people are in the room" choice made before a recording starts.
 *
 * It belongs to one take, not to a setting: it is written when the person picks a number and
 * read once when the take is saved onto its meeting. Auto (the default) stores nothing, so a
 * person who does not answer sees no change.
 */

const KEY = 'last_recording_expected_speakers';

/** Same ceiling the diarization keeps: past ten voices the extra ones are folded into the rest. */
export const MAX_EXPECTED_SPEAKERS = 10;

/** The number chosen for the take, or null for auto. */
export function readExpectedSpeakerCount(): number | null {
  if (typeof sessionStorage === 'undefined') return null;
  const raw = sessionStorage.getItem(KEY);
  const count = raw === null ? NaN : Number(raw);
  return Number.isInteger(count) && count >= 1 && count <= MAX_EXPECTED_SPEAKERS ? count : null;
}

/** Remembers the choice for the take that is about to start. Null clears it back to auto. */
export function writeExpectedSpeakerCount(count: number | null): void {
  if (typeof sessionStorage === 'undefined') return;
  if (count === null) sessionStorage.removeItem(KEY);
  else sessionStorage.setItem(KEY, String(count));
}
