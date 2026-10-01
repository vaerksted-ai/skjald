/**
 * The wording and state rules of Writing up and Unfinished (design handoff v5), kept free of
 * React and Tauri so they can be tested on their own.
 */

export type OutcomeState = 'writing' | 'written' | 'failed';

/** What `api_get_summary` says about the outcome, read as a state of this attempt. */
export function outcomeFromSummary(summary: { status: string; error?: string | null }): {
  state: OutcomeState;
  error: string | null;
} {
  if (summary.status === 'completed') return { state: 'written', error: null };
  if (['failed', 'cancelled', 'error'].includes(summary.status)) return { state: 'failed', error: summary.error ?? null };
  // A completed attempt with nothing in it is reported as idle.
  if (summary.status === 'idle') return { state: 'failed', error: 'The model wrote nothing' };
  return { state: 'writing', error: null };
}

/** The one italic line under the reels, in the order it is shown. */
export const WRITE_UP_LINES = ['Listening back…', 'Writing it up…', 'Almost. Reading it once more.'] as const;

/** Past this share of the estimate the write-up is "almost" there. */
const ALMOST_SHARE = 0.8;

/**
 * Which line to show. Still transcribing the last of the audio: listening back. Then writing;
 * and once the device's own estimate is nearly used up, "Almost".
 */
export function writeUpLineIndex(input: { transcribing: boolean; elapsedSeconds: number; estimateSeconds: number }): number {
  if (input.transcribing) return 0;
  if (input.estimateSeconds > 0 && input.elapsedSeconds >= input.estimateSeconds * ALMOST_SHARE) return 2;
  return 1;
}

/**
 * The line while a recording is being stopped and saved (before the write-up page takes over):
 * "Listening back" while the last of the audio is still being transcribed, "Writing it up" once
 * that is done and the recording is being saved.
 */
export function stopLineIndex(saving: boolean): number {
  return saving ? 1 : 0;
}

/** The caption under the line: how long the meeting was, and where it is being written. */
export function writeUpCaption(clock: string, device: string): string {
  return `${clock} · on this ${device}`;
}

/** Shown when the outcome could not be written. */
export function outcomeFailedNote(error: string | null): string {
  return `The outcome could not be written${error ? `: ${error}` : ''}. The recording and the transcript are kept.`;
}

function wholeMinutes(seconds: number | null): number | null {
  if (seconds === null) return null;
  const m = Math.floor(seconds / 60);
  return m >= 1 ? m : null;
}

/** "The write-up stopped 31 minutes in. Your recording is whole." */
export function unfinishedTitle(transcribedUntil: number | null): string {
  const minutes = wholeMinutes(transcribedUntil);
  const stopped = minutes === null ? 'early' : `${minutes} ${minutes === 1 ? 'minute' : 'minutes'} in`;
  return `The write-up stopped ${stopped}. Your recording is whole.`;
}

/**
 * Why it stopped, in the prototype's voice. The core's reason is free text (often an engine
 * error), so it is matched for the causes a person can do something about, never shown raw.
 */
export function unfinishedBody(reason: string | null, device: string): string {
  const text = (reason ?? '').toLowerCase();
  if (/memory|\boom\b|alloc/.test(text)) {
    return `The ${device} ran low on memory. Try again when it is idle, or read what you have.`;
  }
  if (/sleep|suspend|background/.test(text)) {
    return `The ${device} went to sleep before it finished. Try again while it stays awake, or read what you have.`;
  }
  return 'The transcriber stopped before the end. Try again, or read what you have.';
}

/** "Read 31 min": the button that opens what there is. Under a minute it just says so. */
export function readPartialLabel(transcribedUntil: number | null): string {
  const minutes = wholeMinutes(transcribedUntil);
  return minutes === null ? 'Read what I have' : `Read ${minutes} min`;
}
