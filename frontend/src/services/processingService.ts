import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/** What `api_get_processing_info` reports of a just-saved session. */
export interface ProcessingInfo {
  title: string;
  /** Seconds. */
  duration: number;
  markerCount: number;
  imported: boolean;
  tag: string | null;
  /** The destination the tag's auto-send rule points at. */
  ruleDestination: string | null;
  estimateSeconds: number;
  /** Seconds of the recording the transcript covers; null when unknown. */
  transcribedUntil: number | null;
  audioDuration: number | null;
  failureReason: string | null;
  /** The transcriber stopped early: the transcript ends before the recording does. */
  partial: boolean;
  /** The recording ended in the background, so transcribing was put off until now. */
  deferred: boolean;
}

export interface SummaryState {
  status: string;
  error?: string | null;
}

/** Progress of `api_transcribe_rest`, on the same events a full re-transcription uses. */
export interface RestProgress {
  stage: string;
  progressPercentage: number | null;
  message: string | null;
}

interface IdPayload {
  meetingId?: string;
  meeting_id?: string;
}

const idOf = (payload: IdPayload): string | undefined => payload.meetingId ?? payload.meeting_id;

/** Subscribes to an event; the returned function unsubscribes, even when called before the subscription resolved. */
function subscribe<T>(name: string, handler: (payload: T) => void): () => void {
  let off: UnlistenFn | null = null;
  let cancelled = false;
  listen<T>(name, (event) => handler(event.payload))
    .then((unlisten) => {
      if (cancelled) unlisten();
      else off = unlisten;
    })
    .catch((e) => console.warn(`[processing] could not listen for ${name}:`, e));
  return () => {
    cancelled = true;
    off?.();
  };
}

export const processingService = {
  getInfo: (meetingId: string) => invoke<ProcessingInfo>('api_get_processing_info', { meetingId }),
  getSummary: (meetingId: string) => invoke<SummaryState>('api_get_summary', { meetingId }),
  /** Transcribes only the audio after `transcribedUntil` and appends the lines. */
  transcribeRest: (meetingId: string, language: string | null) =>
    invoke<void>('api_transcribe_rest', { meetingId, language }),
  /**
   * Transcribes the whole recording again with the configured model and replaces every line
   * (corrections and speaker names included). Returns once the run has started; follow it with
   * `watchTranscribeRest`, which listens to the same events.
   */
  retranscribe: (meetingId: string, meetingFolderPath: string, language: string | null, provider: string | null) =>
    invoke<unknown>('start_retranscription_command', { meetingId, meetingFolderPath, language, model: null, provider }),
};

/**
 * The outcome of one session, as the core reports it.
 * These only make the screen prompt; it polls as well.
 */
export function watchOutcome(
  meetingId: string,
  handlers: {
    onWritten: () => void;
    onFailed: (error: string) => void;
  },
): () => void {
  const offs = [
    subscribe<IdPayload>('outcome-written', (p) => {
      if (idOf(p) === meetingId) handlers.onWritten();
    }),
    subscribe<IdPayload & { error: string }>('outcome-failed', (p) => {
      if (idOf(p) === meetingId) handlers.onFailed(p.error);
    }),
  ];
  return () => offs.forEach((off) => off());
}

/** Follows `api_transcribe_rest` for one session. */
export function watchTranscribeRest(
  meetingId: string,
  handlers: {
    onProgress: (progress: RestProgress) => void;
    onComplete: () => void;
    onError: (error: string) => void;
  },
): () => void {
  const offs = [
    subscribe<IdPayload & { stage: string; progress_percentage?: number; message?: string }>(
      'retranscription-progress',
      (p) => {
        if (idOf(p) === meetingId) {
          handlers.onProgress({
            stage: p.stage,
            progressPercentage: p.progress_percentage ?? null,
            message: p.message ?? null,
          });
        }
      },
    ),
    subscribe<IdPayload>('retranscription-complete', (p) => {
      if (idOf(p) === meetingId) handlers.onComplete();
    }),
    subscribe<IdPayload & { error: string }>('retranscription-error', (p) => {
      if (idOf(p) === meetingId) handlers.onError(p.error);
    }),
  ];
  return () => offs.forEach((off) => off());
}
