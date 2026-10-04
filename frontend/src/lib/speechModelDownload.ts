/**
 * Background speech-model downloads for the iPhone Home card (design handoff §1),
 * whichever transcription engine is downloading. Each engine emits its own event
 * names from Rust; this is the one place that maps them onto a single "speech model
 * downloading" state, so a new engine is one entry in SPEECH_MODEL_DOWNLOAD_EVENTS.
 * Pure, so it can be checked without React or Tauri.
 */

export type SpeechEngine = 'whisper' | 'parakeet';

export interface SpeechModelDownloadEvents {
  engine: SpeechEngine;
  progress: string;
  complete: string;
  error: string;
  /** Terminal event for a cancelled download, where the engine has a separate one. */
  cancelled?: string;
}

/** Event names emitted by `whisper_engine/commands.rs` and `parakeet_engine/commands.rs`. */
export const SPEECH_MODEL_DOWNLOAD_EVENTS: readonly SpeechModelDownloadEvents[] = [
  {
    engine: 'whisper',
    progress: 'model-download-progress',
    complete: 'model-download-complete',
    error: 'model-download-error',
    cancelled: 'model-download-cancelled',
  },
  {
    // Parakeet reports cancellation as a progress event with status "cancelled".
    engine: 'parakeet',
    progress: 'parakeet-model-download-progress',
    complete: 'parakeet-model-download-complete',
    error: 'parakeet-model-download-error',
  },
];

/** Payload shared by every engine's progress event (extra fields are ignored). */
export interface SpeechModelProgressPayload {
  modelName?: string;
  progress: number;
  status?: string;
}

export interface SpeechModelDownload {
  engine: SpeechEngine;
  model: string;
  /** 0-99: the card disappears on completion rather than sitting at 100. */
  percent: number;
}

/** In-flight downloads, keyed by engine and model. */
export type SpeechModelDownloads = Readonly<Record<string, SpeechModelDownload>>;

const key = (engine: SpeechEngine, model: string) => `${engine}:${model}`;

/** Fold one progress event in. Completed or cancelled downloads drop out. */
export function applySpeechModelProgress(
  downloads: SpeechModelDownloads,
  engine: SpeechEngine,
  payload: SpeechModelProgressPayload,
): SpeechModelDownloads {
  const model = payload.modelName ?? '';
  const { [key(engine, model)]: _previous, ...rest } = downloads;
  const { progress, status } = payload;
  if (status === 'completed' || status === 'cancelled' || progress >= 100) return rest;
  return {
    ...rest,
    [key(engine, model)]: {
      engine,
      model,
      percent: Math.max(0, Math.min(99, Math.round(progress))),
    },
  };
}

/**
 * A download finished (complete or error). Without a model name, every download
 * of that engine is dropped, since the event can't be matched to one.
 */
export function finishSpeechModelDownload(
  downloads: SpeechModelDownloads,
  engine: SpeechEngine,
  modelName?: string,
): SpeechModelDownloads {
  return Object.fromEntries(
    Object.entries(downloads).filter(([k, d]) =>
      modelName === undefined ? d.engine !== engine : k !== key(engine, modelName),
    ),
  );
}

/**
 * The download the card shows: the least complete one, so the card stays up until
 * every speech model has arrived. Null when nothing is downloading.
 */
export function currentSpeechModelDownload(downloads: SpeechModelDownloads): SpeechModelDownload | null {
  let current: SpeechModelDownload | null = null;
  for (const d of Object.values(downloads)) {
    if (!current || d.percent < current.percent) current = d;
  }
  return current;
}
