/**
 * How long a transcription is taking, for the toast that follows it.
 *
 * The estimate comes from the run itself: the share finished since the first report, over the
 * time that took. It says nothing until enough has happened to be worth saying, because the early
 * seconds (sending the audio, loading a model) are not the pace of the rest.
 */

/** One progress report, with the time it arrived. */
export interface ProgressSample {
  percent: number;
  at: number;
}

const MIN_PERCENT_GAINED = 5;
const MIN_MS_ELAPSED = 15_000;

/** Seconds left, or null while there is too little to go on. */
export function secondsLeft(first: ProgressSample | null, latest: ProgressSample | null): number | null {
  if (!first || !latest) return null;
  const gained = latest.percent - first.percent;
  const took = latest.at - first.at;
  if (gained < MIN_PERCENT_GAINED || took < MIN_MS_ELAPSED) return null;
  const left = ((100 - latest.percent) * took) / gained / 1000;
  return Number.isFinite(left) && left >= 0 ? left : null;
}

/** "45 sec", "3 min", "1 h 20 min". Rounds up so it never says "0". */
export function formatDuration(seconds: number): string {
  const s = Math.max(1, Math.ceil(seconds));
  if (s < 60) return `${s} sec`;
  const minutes = Math.ceil(s / 60);
  if (minutes < 60) return `${minutes} min`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return m === 0 ? `${h} h` : `${h} h ${m} min`;
}

/** The toast's text: what is happening, how far, how long it has gone and about how long is left. */
export function progressText(message: string, percent: number | null, elapsedMs: number, left: number | null): string {
  const parts: string[] = [];
  if (percent !== null) parts.push(`${Math.min(99, Math.round(percent))}%`);
  parts.push(`${formatDuration(elapsedMs / 1000)} so far`);
  if (left !== null) parts.push(`about ${formatDuration(left)} left`);
  return `${message} ${parts.join(' · ')}`;
}
