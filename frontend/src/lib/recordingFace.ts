/**
 * The small pure rules of the recording screen (design handoff v5, "Recording"): what the
 * status pill says and the counter's ghost.
 */

/** The status pill, top-left. */
export function recordingStatusLabel(paused: boolean, interrupted: boolean): string {
  if (interrupted) return 'Paused by a call';
  return paused ? 'Paused' : 'Recording';
}

/** The LCD ghost behind the counter: every digit lit, so "12:41" sits on "88:88". */
export function ghostClock(clock: string): string {
  return clock.replace(/\d/g, '8');
}

/** "DA · EN · on device": the languages heard so far (none yet: just where it runs). */
export function hearingLabel(languages: string[], where: string): string {
  const codes = languages.map((l) => l.toUpperCase()).join(' · ');
  return codes ? `${codes} · ${where}` : where;
}
