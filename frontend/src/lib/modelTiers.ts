/**
 * Settings > Models, the spec's "Standard / Large" choice for the Transcriber and the Writer
 * (design handoff, "Settings follow-up: upgrade and models"). Standard is what this device
 * recommends; Large is one step up a size ladder. Choosing Large downloads it first and keeps
 * the old model in use until it lands, then switches; going back to Standard is instant.
 * Pure: names, sizes and wording in, tiers out. The component does the downloading.
 */
import { formatModelSize } from '@/components/settings/modelRows';
import { getSummaryModelSizeMb } from '@/lib/onboarding-summary-model';

export type Tier = 'standard' | 'large' | 'danish';
export type SpeechProvider = 'localWhisper' | 'parakeet' | 'hviske';

export interface TierModel {
  provider: SpeechProvider | 'builtin-ai';
  /** The model's id for the core (a Whisper file name, a Parakeet id or an outcome model). */
  model: string;
  /** What the row calls it. */
  name: string;
  sizeMb: number;
}

export interface Tiers {
  standard: TierModel;
  /** Null when Standard already is the largest this device offers. */
  large: TierModel | null;
  /** The Danish-only model, offered once its files are on the device. */
  danish?: TierModel;
}

/** hviske-v5-tiny: Danish only, far more accurate for Danish than Whisper (fp32 encoder + int8 decoder). */
export const HVISKE_MODEL: TierModel = { provider: 'hviske', model: 'hviske-v5-tiny', name: 'hviske, Danish only', sizeMb: 770 };

/** Whisper's quantized and full sizes (MB), as the core's catalog lists them. */
const WHISPER_SIZE_MB: Record<string, number> = {
  'small-q5_1': 181,
  'large-v3-turbo-q5_0': 547,
  'large-v3-q5_0': 1031,
  'large-v3-turbo': 1549,
  'large-v3': 2951,
};
const PARAKEET_SIZE_MB = 670;

const WHISPER_NAME: Record<string, string> = {
  'small-q5_1': 'Whisper small',
  'large-v3-turbo-q5_0': 'Whisper large-v3-turbo, compact',
  'large-v3-q5_0': 'Whisper large-v3, compact',
  'large-v3-turbo': 'Whisper large-v3-turbo',
  'large-v3': 'Whisper large-v3',
};

/** Smallest to largest. A phone stops at the compact large-v3: the full ones do not fit its memory. */
const PHONE_LADDER = ['small-q5_1', 'large-v3-turbo-q5_0', 'large-v3-q5_0'];
const DESKTOP_LADDER = ['small-q5_1', 'large-v3-turbo-q5_0', 'large-v3-turbo', 'large-v3'];

function whisperModel(model: string): TierModel {
  return { provider: 'localWhisper', model, name: WHISPER_NAME[model] ?? model, sizeMb: WHISPER_SIZE_MB[model] ?? 0 };
}

/**
 * The Transcriber's tiers from the engine this device recommends (`api_get_recommended_transcript_engine`).
 * Parakeet stays the Standard where it is recommended (a CPU-only desktop); Large is then compact Whisper.
 */
export function speechTiers(recommended: { provider: string; model: string }, touch: boolean): Tiers {
  const ladder = touch ? PHONE_LADDER : DESKTOP_LADDER;
  if (recommended.provider === 'parakeet') {
    return {
      standard: { provider: 'parakeet', model: recommended.model, name: 'Parakeet', sizeMb: PARAKEET_SIZE_MB },
      large: whisperModel('large-v3-turbo-q5_0'),
    };
  }
  const at = ladder.indexOf(recommended.model);
  return {
    standard: whisperModel(recommended.model),
    large: at >= 0 && at < ladder.length - 1 ? whisperModel(ladder[at + 1]) : null,
  };
}

const WRITER_LADDER = ['gemma3:1b', 'qwen3.5:2b', 'qwen3.5:4b'];
const WRITER_NAME: Record<string, string> = {
  'gemma3:1b': 'Gemma 3 1B',
  'qwen3.5:2b': 'Qwen 3.5 2B',
  'qwen3.5:4b': 'Qwen 3.5 4B',
};

function writerModel(model: string): TierModel {
  return { provider: 'builtin-ai', model, name: WRITER_NAME[model] ?? model, sizeMb: getSummaryModelSizeMb(model) };
}

/** The Writer's tiers from the outcome model this device recommends (`builtin_ai_get_recommended_model`). */
export function writerTiers(recommended: string): Tiers {
  const at = WRITER_LADDER.indexOf(recommended);
  return {
    standard: writerModel(recommended),
    large: at >= 0 && at < WRITER_LADDER.length - 1 ? writerModel(WRITER_LADDER[at + 1]) : null,
  };
}

/**
 * Which tier a stored model is. Null for a model that is neither (a custom one): nothing is selected.
 * The provider must match too, so an Ollama or cloud model that shares a name is not mistaken for one.
 */
export function activeTier(current: { provider?: string; model?: string } | null, tiers: Tiers): Tier | null {
  if (!current?.model) return null;
  const is = (m: TierModel) => current.model === m.model && current.provider === m.provider;
  if (tiers.danish && is(tiers.danish)) return 'danish';
  if (tiers.large && is(tiers.large)) return 'large';
  if (is(tiers.standard)) return 'standard';
  return null;
}

export type TierStatus =
  | { kind: 'ready' }
  | { kind: 'missing' }
  | { kind: 'downloading'; progress: number }
  | { kind: 'error' };

/** The line under a tier: size, and what state it is in. "1.0 GB · in use", "547 MB · Wi-Fi download". */
export function tierLine(model: TierModel, status: TierStatus, inUse: boolean): string {
  const size = formatModelSize(model.sizeMb);
  if (status.kind === 'downloading') return `${size} · Downloading ${Math.round(status.progress)}%`;
  if (status.kind === 'error') return `${size} · Download failed`;
  if (status.kind === 'missing') return `${size} · Downloads when you choose it`;
  return `${size} · ${inUse ? 'in use' : 'installed'}`;
}

/** Said under the Writer when Large is the choice: it runs next to the speech model in the same memory. */
export const LARGE_WRITER_NOTE =
  'Needs about 6 GB of free memory. If Skjald closes while writing, go back to Standard.';
