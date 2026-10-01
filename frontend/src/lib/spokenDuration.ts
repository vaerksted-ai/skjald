/** "12 minutes 4 seconds", "1 hour 2 minutes", "9 seconds": a duration said the way VoiceOver should read it. */
export function spokenDuration(totalSeconds: number): string {
  const total = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const unit = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;
  const parts: string[] = [];
  if (h > 0) parts.push(unit(h, 'hour'));
  if (m > 0) parts.push(unit(m, 'minute'));
  // Seconds only until the first minute and below an hour: past that they are noise.
  if (h === 0 && (s > 0 || parts.length === 0)) parts.push(unit(s, 'second'));
  return parts.join(' ');
}

/**
 * What to announce (politely) while recording: nothing until a full minute has passed, then the
 * elapsed time once per minute. A per-second live region would drown out everything else.
 */
export function minuteAnnouncement(totalSeconds: number): string {
  const minutes = Math.floor(Math.max(0, totalSeconds) / 60);
  return minutes < 1 ? '' : `Recording, ${spokenDuration(minutes * 60)}`;
}
