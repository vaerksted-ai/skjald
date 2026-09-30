import { formatMoment } from '@/components/session/sessionFormat';
import { formatDurationMinutes } from '@/lib/timeline';

/**
 * The wording and state rules of Processing and Transcription failed (design
 * handoff v4), kept free of React and Tauri so they can be tested on their own.
 */

export type StepState = 'done' | 'busy' | 'wait' | 'failed';

export interface ProcessingStep {
  label: string;
  meta?: string;
  state: StepState;
}

export type OutcomeState = 'writing' | 'written' | 'failed';
export type SendState = 'pending' | 'sent' | 'failed';

function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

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

/** The automatic send, from the deliveries of the session: one success settles it, only failures fail it. */
export function sendFromDeliveries(deliveries: { status: string }[]): SendState {
  if (deliveries.some((d) => d.status === 'success')) return 'sent';
  if (deliveries.length > 0 && deliveries.every((d) => d.status === 'failed')) return 'failed';
  return 'pending';
}

export interface StepsInput {
  /** "phone", "iPad", "Mac" or "computer". */
  device: string;
  /** Uppercase language codes of the transcript, "DA · EN". */
  languages: string[];
  imported: boolean;
  markerCount: number;
  noteCount: number;
  tag: string | null;
  /** The destination the tag's auto-send rule points at. */
  ruleDestination: string | null;
  outcome: OutcomeState;
  send: SendState;
}

/** The three steps: transcribed, writing the outcome, sent (or ready to send). */
export function processingSteps(input: StepsInput): ProcessingStep[] {
  const written = input.outcome === 'written';
  const counts = input.imported
    ? 'from file'
    : `${plural(input.markerCount, 'marker', 'markers')} · ${plural(input.noteCount, 'note', 'notes')}`;
  const languages = input.languages.map((l) => l.toUpperCase()).join(' · ');

  let third: ProcessingStep;
  if (!input.ruleDestination) {
    third = { label: 'Ready to send', meta: 'waits for you', state: written ? 'done' : 'wait' };
  } else if (written && input.send === 'failed') {
    third = { label: `Not sent to ${input.ruleDestination}`, meta: 'send it from Share', state: 'failed' };
  } else {
    third = {
      label: `Sent to ${input.ruleDestination}`,
      meta: `${input.tag ?? 'Tag'} · automatic`,
      state: !written ? 'wait' : input.send === 'sent' ? 'done' : 'busy',
    };
  }

  return [
    { label: `Transcribed on this ${input.device}`, meta: languages || undefined, state: 'done' },
    {
      label: 'Writing the outcome',
      meta: counts,
      state: written ? 'done' : input.outcome === 'failed' ? 'failed' : 'busy',
    },
    third,
  ];
}

/**
 * The line under the steps. The estimate is the device's own speed; the second
 * sentence is fixed. An imported file says how much audio it is working through.
 */
export function processingNoteText(
  device: string,
  estimateSeconds: number,
  imported = false,
  durationSeconds = 0,
): string {
  const minutes = Math.max(1, Math.round(estimateSeconds / 60));
  const about = minutes === 1 ? 'About a minute' : `About ${minutes} minutes`;
  const subject = imported
    ? `${Math.max(1, Math.round(durationSeconds / 60))} minutes of audio`
    : 'a meeting this length';
  return `${about} for ${subject} on this ${device}. You can keep working; it finishes in the background and tells you when the outcome is ready.`;
}

/** Shown in place of the note when the outcome could not be written. */
export function outcomeFailedNote(error: string | null): string {
  return `The outcome could not be written${error ? `: ${error}` : ''}. The recording and the transcript are kept.`;
}

/** "31 minutes", "1 minute"; null under a minute. */
function wholeMinutes(seconds: number): string | null {
  const m = Math.floor(seconds / 60);
  return m >= 1 ? plural(m, 'minute', 'minutes') : null;
}

/** The banner: what stopped, and exactly which part is missing. */
export function failedBanner(transcribedUntil: number | null): string {
  const safe = 'The recording is intact and nothing was lost';
  if (transcribedUntil === null) {
    return `The transcriber stopped before the end. ${safe} — only the text at the end is missing.`;
  }
  const minutes = wholeMinutes(transcribedUntil);
  const stopped = minutes ? `${minutes} in` : 'less than a minute in';
  return `The transcriber stopped ${stopped}. ${safe} — only the text after ${formatMoment(transcribedUntil)} is missing.`;
}

export interface KeptRow {
  label: string;
  meta: string;
}

/** "What you still have": the recording, the transcript so far, the user's own notes and marks. */
export function keptRows(input: {
  audioDuration: number | null;
  transcribedUntil: number | null;
  lines: number;
  notes: number;
  marks: number;
}): KeptRow[] {
  return [
    {
      label: 'The recording',
      meta: input.audioDuration !== null ? `Whole · ${formatDurationMinutes(input.audioDuration)}` : 'Whole',
    },
    {
      label: input.transcribedUntil !== null ? `Transcript to ${formatMoment(input.transcribedUntil)}` : 'Transcript so far',
      meta: plural(input.lines, 'line', 'lines'),
    },
    {
      label: 'Your notes and marks',
      meta: `${plural(input.notes, 'note', 'notes')} · ${plural(input.marks, 'mark', 'marks')}`,
    },
  ];
}

/** "Why it stopped": the reason the core reported, then what Skjald did about it. */
export function failedReason(reason: string | null): string {
  const kept = 'Skjald kept what it had rather than throwing the session away.';
  const trimmed = reason?.trim();
  if (!trimmed) return `The transcriber stopped before it reached the end. ${kept}`;
  return `${/[.!?]$/.test(trimmed) ? trimmed : `${trimmed}.`} ${kept}`;
}

/** The reason once the rest is transcribed. */
export function completedReason(audioDuration: number | null, outcomeRewritten: boolean): string {
  const minutes = audioDuration !== null ? wholeMinutes(audioDuration) : null;
  const transcribed = minutes ? `The full ${minutes} are transcribed` : 'The full recording is transcribed';
  return outcomeRewritten ? `${transcribed} and the outcome has been rewritten.` : `${transcribed}.`;
}

/** "Read the 31 minutes I have". */
export function readPartialLabel(transcribedUntil: number | null): string {
  const minutes = transcribedUntil !== null ? wholeMinutes(transcribedUntil) : null;
  return minutes ? `Read the ${minutes} I have` : 'Read what I have';
}

/** "Working through 21 minutes": what is left of the recording. */
export function workingLabel(transcribedUntil: number | null, audioDuration: number | null): string {
  if (transcribedUntil === null || audioDuration === null) return 'Transcribing the rest';
  const left = Math.max(1, Math.round((audioDuration - transcribedUntil) / 60));
  return `Working through ${plural(left, 'minute', 'minutes')}`;
}
