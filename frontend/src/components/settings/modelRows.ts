import type { DeviceKind } from '../../hooks/usePlatform';
import { getModelDisplayName as parakeetFriendlyName } from '../../lib/parakeet';

/**
 * What the Models page says about each model and where the outcome goes (design handoff v4,
 * prototype `models`). Pure: the status of a model in, the row's wording and buttons out.
 */

/* ---------------------------------------------------------------- Model rows */

export type ModelState = 'available' | 'missing' | 'downloading' | 'error' | 'corrupted';

export interface ModelStatusInfo {
  state: ModelState;
  /** 0 to 100, while downloading. */
  progress: number;
  error: string | null;
}

/** Whisper's and Parakeet's status, which are one shape. */
export type EngineStatus =
  | 'Available'
  | 'Missing'
  | { Downloading: { progress: number } }
  | { Error: string }
  | { Corrupted: { file_size: number; expected_min_size: number } };

export function engineStatus(status: EngineStatus): ModelStatusInfo {
  if (status === 'Available') return { state: 'available', progress: 0, error: null };
  if (status === 'Missing') return { state: 'missing', progress: 0, error: null };
  if ('Downloading' in status) return { state: 'downloading', progress: status.Downloading.progress, error: null };
  if ('Error' in status) return { state: 'error', progress: 0, error: status.Error };
  return { state: 'corrupted', progress: 0, error: null };
}

/** The built-in outcome models' status, as `builtin_ai_list_models` reports it. */
export interface BuiltinStatus {
  type: 'not_downloaded' | 'downloading' | 'available' | 'corrupted' | 'error';
  progress?: number;
}

export function builtinStatus(status: BuiltinStatus, progress?: number): ModelStatusInfo {
  switch (status.type) {
    case 'available':
      return { state: 'available', progress: 0, error: null };
    case 'downloading':
      return { state: 'downloading', progress: progress ?? status.progress ?? 0, error: null };
    case 'corrupted':
      return { state: 'corrupted', progress: 0, error: null };
    case 'error':
      return { state: 'error', progress: 0, error: null };
    case 'not_downloaded':
      return { state: 'missing', progress: 0, error: null };
  }
}

/** "3.1 GB", "600 MB": the prototype writes the unit after a space. */
export function formatModelSize(sizeMb: number): string {
  if (sizeMb >= 1000) return `${(sizeMb / 1000).toFixed(1)} GB`;
  return `${Math.round(sizeMb)} MB`;
}

export type ModelAction = 'use' | 'remove' | 'download' | 'retry' | 'redownload' | 'cancel';

export const MODEL_ACTION_LABELS: Record<ModelAction, string> = {
  use: 'Use',
  remove: 'Remove',
  download: 'Download',
  retry: 'Retry',
  redownload: 'Download again',
  cancel: 'Cancel',
};

export interface ModelRowInput {
  status: ModelStatusInfo;
  /** The model the app transcribes or writes with now. */
  inUse: boolean;
  /** A cancel is being confirmed by the engine. */
  cancelling?: boolean;
  /** False when the engine cannot stop a download (Ollama's pull). */
  cancellable?: boolean;
  /** "3.1 GB": `formatModelSize`, or the size as the engine reports it. */
  sizeLabel: string;
  /** A few words on what the model is good for ("English only"). Shown unless the model is in use. */
  detail?: string;
  recommended?: boolean;
  /** How far a download is, beyond the percentage ("120.3 of 800.0 MiB · 4.2 MiB/s"). */
  progressNote?: string;
}

export interface ModelRowSpec {
  description: string;
  /** The description is an error and reads in the signal colour. */
  problem: boolean;
  /** 0 to 100 while downloading; null shows no bar. */
  progress: number | null;
  actions: ModelAction[];
}

/** Prototype rows: "3.1 GB · in use", "1.5 GB", "600 MB · English only, no language choice". */
export function modelRowSpec({
  status,
  inUse,
  cancelling = false,
  cancellable = true,
  sizeLabel,
  detail,
  recommended,
  progressNote,
}: ModelRowInput): ModelRowSpec {
  const size = sizeLabel;
  const join = (...parts: (string | false | undefined)[]) => parts.filter(Boolean).join(' · ');
  switch (status.state) {
    case 'available':
      return {
        description: join(size, inUse ? 'in use' : recommended && 'recommended', !inUse && detail),
        problem: false,
        progress: null,
        actions: inUse ? ['remove'] : ['use', 'remove'],
      };
    case 'missing':
      return {
        description: join(size, recommended && 'recommended', detail),
        problem: false,
        progress: null,
        actions: ['download'],
      };
    case 'downloading':
      return {
        description: cancelling ? 'Cancelling…' : join(`Downloading · ${Math.round(status.progress)}%`, progressNote),
        problem: false,
        progress: status.progress,
        actions: cancelling || !cancellable ? [] : ['cancel'],
      };
    case 'error':
      return {
        description: status.error ? `The download failed. ${status.error}` : 'The download failed.',
        problem: true,
        progress: null,
        actions: ['retry'],
      };
    case 'corrupted':
      return {
        description: 'The file is damaged. Remove it or download it again.',
        problem: true,
        progress: null,
        actions: ['remove', 'redownload'],
      };
  }
}

const WHISPER_NAMES: Record<string, string> = {
  small: 'Small',
  'medium-q5_0': 'Medium',
  'large-v3-q5_0': 'Large V3 Compressed',
  'large-v3-turbo': 'Large V3 Turbo',
  'large-v3': 'Large V3',
};

export function whisperDisplayName(model: string): string {
  return `Whisper ${WHISPER_NAMES[model] ?? model}`;
}

export function parakeetDisplayName(model: string): string {
  return `Parakeet ${parakeetFriendlyName(model)}`;
}

/** The transcription model's name, from the saved config. Empty when none is chosen. */
export function transcriptionModelName(provider: string, model: string): string {
  if (!model) return '';
  if (provider === 'localWhisper') return whisperDisplayName(model);
  if (provider === 'parakeet') return parakeetDisplayName(model);
  return model;
}

/* ------------------------------------------------------------- Outcome model */

export type OutcomeProvider = 'builtin-ai' | 'ollama' | 'claude' | 'groq' | 'openai' | 'openrouter' | 'custom-openai';

/** Chips: short, because the row above them says what the choice means. */
export const OUTCOME_PROVIDER_LABELS: Record<OutcomeProvider, string> = {
  'builtin-ai': 'Built-in',
  ollama: 'Ollama',
  claude: 'Claude',
  groq: 'Groq',
  openai: 'OpenAI',
  openrouter: 'OpenRouter',
  'custom-openai': 'Custom endpoint',
};

/**
 * The providers offered as chips. An iPhone or iPad runs the built-in model in the app and has
 * no Ollama to talk to; cloud accounts are a desktop option. The custom endpoint is its own row
 * on every device, so it is not a chip.
 */
export function outcomeProvidersFor(device: DeviceKind): OutcomeProvider[] {
  return device === 'iphone' || device === 'ipad'
    ? ['builtin-ai']
    : ['builtin-ai', 'ollama', 'claude', 'groq', 'openai', 'openrouter'];
}

function hostOf(endpoint: string | null | undefined): string | null {
  if (!endpoint?.trim()) return null;
  try {
    return new URL(endpoint.trim()).hostname;
  } catch {
    return null;
  }
}

function isThisMachine(host: string): boolean {
  return host === 'localhost' || host === '[::1]' || host.startsWith('127.') || host.endsWith('.localhost');
}

/** The host of an endpoint that is not this machine, or null. */
function remoteHost(endpoint: string | null | undefined): string | null {
  const host = hostOf(endpoint);
  return host && !isThisMachine(host) ? host : null;
}

/**
 * Where the transcript text goes when an outcome is written or a question is asked: null when it
 * stays on the device, otherwise who receives it. The Ask command uses the same configured model.
 */
export function outcomeRecipient(config: {
  provider: OutcomeProvider;
  ollamaEndpoint?: string | null;
  customOpenAIEndpoint?: string | null;
}): string | null {
  switch (config.provider) {
    case 'claude':
      return 'Claude (Anthropic)';
    case 'groq':
      return 'Groq';
    case 'openai':
      return 'OpenAI';
    case 'openrouter':
      return 'OpenRouter';
    case 'custom-openai':
      return remoteHost(config.customOpenAIEndpoint);
    case 'ollama':
      return remoteHost(config.ollamaEndpoint);
    case 'builtin-ai':
      return null;
  }
}

/** The signal-tinted note under the provider, or null when nothing leaves the device. */
export function outcomePrivacyNote(recipient: string | null, deviceName: string): string | null {
  return recipient
    ? `Outcomes and Ask send the transcript text to ${recipient}. The recording stays on this ${deviceName}.`
    : null;
}

/** The line under the Provider chips. */
export function providerDescription(provider: OutcomeProvider, deviceName: string): string {
  switch (provider) {
    case 'builtin-ai':
      return `Runs inside Skjald, on this ${deviceName}.`;
    case 'ollama':
      return `Runs in Ollama, on this ${deviceName} unless you point it elsewhere.`;
    case 'custom-openai':
      return 'An OpenAI-compatible endpoint you control.';
    default:
      return `Runs at ${OUTCOME_PROVIDER_LABELS[provider]}, with your own key.`;
  }
}

/**
 * The Transcription page's Models row: "Whisper Large V3 · gemma3:1b · on this Mac", or, when the
 * outcome model is a cloud one, "Whisper Large V3 · OpenAI · transcription on this Mac".
 */
export function modelsSummaryLine({
  transcription,
  outcomeModel,
  outcomeProvider,
  recipient,
  deviceName,
}: {
  transcription: string;
  outcomeModel: string;
  outcomeProvider: OutcomeProvider;
  recipient: string | null;
  deviceName: string;
}): string {
  if (recipient) {
    const who = outcomeModel || OUTCOME_PROVIDER_LABELS[outcomeProvider];
    return [transcription, who, `transcription on this ${deviceName}`].filter(Boolean).join(' · ');
  }
  return [transcription, outcomeModel, `on this ${deviceName}`].filter(Boolean).join(' · ');
}
