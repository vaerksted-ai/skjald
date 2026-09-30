/**
 * The small pure rules of the recording screen (design handoff v5, "Recording"): what the
 * status pill and hint say, where a marker's pin sits on the wave, and the counter's ghost.
 */

/** The status pill, top-left. */
export function recordingStatusLabel(paused: boolean, interrupted: boolean): string {
  if (interrupted) return 'Paused by a call';
  return paused ? 'Paused' : 'Recording';
}

/** The hint under the live line. */
export function markHint(count: number): string {
  if (count <= 0) return 'Tap the wave to mark a moment';
  return `${count} ${count === 1 ? 'moment' : 'moments'} marked`;
}

/** The LCD ghost behind the counter: every digit lit, so "12:41" sits on "88:88". */
export function ghostClock(clock: string): string {
  return clock.replace(/\d/g, '8');
}

/**
 * Where marker number `index`, dropped `t` seconds in, is pinned along the wave, in percent
 * (the prototype's spread: it keeps pins apart and off the edges rather than plotting time).
 */
export function markPinX(t: number, index: number): number {
  return 6 + ((Math.floor(Math.abs(t)) * 7 + index * 23) % 88);
}

/** "DA · EN · on device": the languages heard so far (none yet: just where it runs). */
export function hearingLabel(languages: string[], where: string): string {
  const codes = languages.map((l) => l.toUpperCase()).join(' · ');
  return codes ? `${codes} · ${where}` : where;
}
