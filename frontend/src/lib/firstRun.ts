import type { DeviceKind } from '../hooks/usePlatform';
import type { PermissionStatus } from '../types/onboarding';
import type { CallAudioPermission } from '../services/permissionService';
import { DEFAULT_PARAKEET_MODEL, DEFAULT_WHISPER_MODEL } from '../constants/modelDefaults';
import { getSummaryModelSizeMb } from './onboarding-summary-model';
import { hearsSystemAudio } from './callAudio';

/**
 * First run (design handoff v4, "First run"): one screen that says what Skjald is and asks for
 * the microphone, a plainer one for when it was refused, and an install screen that fetches the
 * models. Everything that decides what those screens say is here, so it can be tested without a
 * DOM. The screens themselves are components/onboarding.
 */

/** "iPhone", "iPad", "Mac", or "computer" where the design has no device. */
export function firstRunDeviceName(device: DeviceKind): string {
  switch (device) {
    case 'iphone':
      return 'iPhone';
    case 'ipad':
      return 'iPad';
    case 'mac':
      return 'Mac';
    case 'other':
      return 'computer';
  }
}

/** The order of the first-run screens. The denied view is a state of the first, not a step. */
export const FIRST_RUN_STEPS = ['welcome', 'install'] as const;
export type FirstRunStep = (typeof FIRST_RUN_STEPS)[number];

/**
 * The screen for a step number saved by an earlier build. Those had six steps (welcome, overview,
 * two model choices, download, permissions); anything past the first now means "install".
 */
export function firstRunStep(stepNumber: number): FirstRunStep {
  return stepNumber <= 1 ? 'welcome' : 'install';
}

/** The word for the device in running copy: "phone", "iPad", "Mac", "computer". */
export function firstRunDeviceWord(device: DeviceKind): string {
  return device === 'iphone' ? 'phone' : firstRunDeviceName(device);
}

/** The screens of the first step: what Skjald is, the microphone, then the reminders. */
export type WelcomeStage = 'intro' | 'microphone' | 'calendar' | 'notifications' | 'watch';

/**
 * The progress bar on top (README v5.1: Intro, Microphone, Calendar, Notifications, Apple Watch,
 * then the model download). The Apple Watch step is there only while a watch is paired ("the
 * watch step is skipped if no watch is paired"), so the count is 5 with a watch and 4 without.
 * The model download is its own screen and not counted.
 */
export const WELCOME_STAGES: readonly WelcomeStage[] = ['intro', 'microphone', 'calendar', 'notifications'];

/** `microphone` is the permissions checklist: the microphone and, on a Mac, call audio. */
export function welcomeStages(watchPaired: boolean): readonly WelcomeStage[] {
  return watchPaired ? [...WELCOME_STAGES, 'watch'] : WELCOME_STAGES;
}

export function welcomeProgress(stage: WelcomeStage, watchPaired = false): { step: number; of: number; label: string } {
  const stages = welcomeStages(watchPaired);
  const of = stages.length;
  const step = stages.indexOf(stage) + 1;
  return { step, of, label: `Step ${step} of ${of}` };
}

export interface WelcomePoint {
  n: string;
  text: string;
}

export interface WelcomeCopy {
  eyebrow: string;
  title: string;
  body: string;
  points: readonly WelcomePoint[];
  /** The intro's button. */
  next: string;
  /** The second screen: a checklist of what Skjald may hear. `others` is the Mac only (call audio). */
  permissions: {
    title: string;
    body: string;
    mine: string;
    others: string | null;
    allowSystemAudio: string;
    enabled: string;
    footnote: string;
  };
  /** Use the device's own calendars (iOS only), connect Google or Outlook Calendar, or not now. */
  calendar: {
    title: string;
    body: string;
    points: readonly WelcomePoint[];
    /** iPhone and iPad: the one-button screen (Continue raises the system prompt; Google and Outlook are in Settings). */
    devicePoints: readonly WelcomePoint[];
    google: string;
    outlook: string;
    apple: string;
  };
  /** Asked only after the explanation; Skjald reads the calendar on this device. */
  notifications: { title: string; body: string };
  /** Only while a watch is paired; Skjald is installed on it by the Watch app, so there is nothing to allow. */
  watch: { title: string; body: string; points: readonly WelcomePoint[]; install: string; none: string };
  notNow: string;
}

/**
 * The prototype's onboarding copy (README section 3): two screens, then the model download.
 * iPhone and iPad record the room only, so their first point says "the room" and nothing about
 * calls (README section 5), unless the build can capture call audio (`callAudioSupported`);
 * desktops may also record a call. The Mac's System Audio Recording
 * permission is not asked here: it is asked on the first Record, from the sidebar's permission card.
 */
export function welcomeCopy(device: DeviceKind, callAudioSupported = false): WelcomeCopy {
  const word = firstRunDeviceWord(device);
  const hearsCalls = hearsSystemAudio(device, callAudioSupported);
  // The model picker is desktop only (Settings > Developer > Models): Claude, Groq, OpenAI,
  // OpenRouter or a custom endpoint write the outcome and receive the transcript text. The
  // phones use the built-in model, so their upload promise needs no caveat.
  const outsideModel = device === 'mac' || device === 'other';
  return {
    eyebrow: 'Skjald',
    title: `Meetings, remembered. On your ${word} only.`,
    body: `Press Record ${hearsCalls ? 'in the room or on a call' : 'in the room'}. Skjald listens in any language and writes what was decided, who does what, and what was left open. ${
      outsideModel
        ? 'Nothing is uploaded unless you turn on Skjald Cloud or choose an outside model for the write-up.'
        : 'Nothing is uploaded unless you turn on Skjald Cloud.'
    }`,
    points: [
      { n: '01', text: hearsCalls ? 'Record the room or a call' : 'Record the room' },
      { n: '02', text: 'Read the outcome, ask it anything' },
      { n: '03', text: 'Send it where your work lives' },
    ],
    next: 'Continue',
    permissions: {
      title: 'Allow Skjald to transcribe your meetings.',
      body: `Skjald listens only while you record, and transcribes on this ${word}. Audio never leaves it unless you turn on Skjald Cloud.${
        outsideModel ? ' An outside model for the write-up only receives the transcript text.' : ''
      }`,
      mine: 'Transcribe my voice',
      others: device === 'mac' ? 'Transcribe other people\u2019s voices' : null,
      allowSystemAudio: 'Allow system audio',
      enabled: 'Enabled',
      footnote:
        device === 'mac'
          ? 'Other people\u2019s voices are needed to record calls, not the room. You can change both in System Settings.'
          : 'You can change this in Settings.',
    },
    calendar: {
      title: 'See today\u2019s meetings.',
      body: `Skjald reads your calendar to show what is next. The events stay on this ${word}.`,
      points: [
        { n: '01', text: device === 'iphone' || device === 'ipad' || device === 'mac' ? 'Works with Apple Calendar, Google and Outlook' : 'Works with Google and Outlook' },
        { n: '02', text: 'Uses title, time, place and attendees' },
        { n: '03', text: 'Disconnect any time in Settings' },
      ],
      devicePoints: [
        { n: '01', text: `Uses the calendars on this ${word}` },
        { n: '02', text: 'Uses title, time, place and attendees' },
        { n: '03', text: 'Add Google or Outlook, or turn it off, in Settings' },
      ],
      google: 'Connect Google Calendar',
      outlook: 'Connect Outlook Calendar',
      apple: 'Use the calendars on this ' + word,
    },
    notifications: {
      title: 'A reminder before each meeting',
      body: 'Skjald tells you 5 minutes ahead, so you remember to record. It also tells you when a write-up is ready. Nothing is sent anywhere.',
    },
    watch: {
      title: 'Record from your wrist.',
      body: 'If you wear an Apple Watch, Skjald installs on it. Recordings are saved on the watch and sent to the phone.',
      points: [
        { n: '01', text: 'Start from the meeting reminder' },
        { n: '02', text: 'Sent when the phone is near' },
        { n: '03', text: 'Skip this if you have no watch' },
      ],
      install: 'Install on Apple Watch',
      none: 'No watch',
    },
    notNow: 'Not now',
  };
}

/** Which first screen shows: the ask, or the plain explanation after a refusal or "Not now". */
export type WelcomeView = 'ask' | 'denied';

export function welcomeView(microphone: PermissionStatus, declined: boolean): WelcomeView {
  return microphone === 'denied' || declined ? 'denied' : 'ask';
}

/** The core answers the microphone request with a boolean; anything else is a refusal. */
export function microphoneAnswer(granted: boolean | null): PermissionStatus {
  return granted === true ? 'authorized' : 'denied';
}

export interface DeniedCopy {
  title: string;
  body: string;
  pathLabel: string;
  path: string;
  /**
   * What the second button does. Before Skjald has ever asked, the system has nothing to open
   * (the app is not in the Microphone list yet), so it asks. After a refusal the Mac opens System
   * Settings; iOS has no way to open the app's page from here, so it looks again once the person
   * is back.
   */
  action: { kind: 'ask' | 'open-settings' | 'recheck'; label: string };
  skip: string;
}

export function deniedCopy(device: DeviceKind, asked: boolean): DeniedCopy {
  const path =
    device === 'mac'
      ? 'System Settings → Privacy & Security → Microphone → Skjald'
      : device === 'iphone' || device === 'ipad'
        ? 'Settings → Skjald → Microphone'
        : 'Your system settings, under Privacy → Microphone → Skjald';
  const action: DeniedCopy['action'] = !asked
    ? { kind: 'ask', label: 'Continue' }
    : device === 'mac'
      ? { kind: 'open-settings', label: 'Open System Settings' }
      : { kind: 'recheck', label: 'Check again' };
  return {
    title: 'Skjald cannot hear anything.',
    body: 'Microphone access is off, so there is nothing for Skjald to record. Everything else — saved sessions, search, export — still works.',
    pathLabel: 'Where to turn it on',
    path,
    action,
    skip: 'Continue without recording',
  };
}

// --- Models -----------------------------------------------------------------------------

export type TranscriptProvider = 'parakeet' | 'localWhisper';

export interface EngineOption {
  provider: TranscriptProvider;
  model: string;
  name: string;
  description: string;
  sizeMb: number;
}

/** The speech models onboarding offers; the system's recommendation is one of them. */
export const ENGINE_OPTIONS: readonly EngineOption[] = [
  {
    provider: 'localWhisper',
    model: DEFAULT_WHISPER_MODEL,
    name: 'Whisper large-v3-turbo',
    description: 'The most accurate transcription available, running fully on this device.',
    sizeMb: 1600,
  },
  {
    provider: 'parakeet',
    model: DEFAULT_PARAKEET_MODEL,
    name: 'Parakeet',
    description: 'Fast, real-time transcription that runs well on any hardware, including CPU-only machines.',
    sizeMb: 670,
  },
  {
    provider: 'localWhisper',
    model: 'large-v3-turbo-q5_0',
    name: 'Whisper large-v3-turbo (compact)',
    description: 'Near the full model\'s accuracy in a third of the size. Reads Danish and other languages well.',
    sizeMb: 547,
  },
  {
    provider: 'localWhisper',
    model: 'small-q5_1',
    name: 'Whisper small (compact)',
    description: 'The smallest Whisper worth using; for phones with less memory.',
    sizeMb: 181,
  },
  {
    provider: 'localWhisper',
    model: 'large-v3',
    name: 'Whisper large-v3',
    description: 'Full precision, highest possible accuracy. Slower and larger than the default.',
    sizeMb: 2900,
  },
  {
    provider: 'localWhisper',
    model: 'medium-q5_0',
    name: 'Whisper medium',
    description: 'Balanced accuracy and speed, with a smaller download.',
    sizeMb: 514,
  },
  {
    provider: 'localWhisper',
    model: 'small',
    name: 'Whisper small',
    description: 'The fastest local option, with good quality for quick transcription.',
    sizeMb: 466,
  },
];

export interface SummaryOption {
  model: string;
  name: string;
  description: string;
  sizeMb: number;
}

const SUMMARY_MODELS: readonly Omit<SummaryOption, 'sizeMb'>[] = [
  { model: 'qwen3.5:4b', name: 'Qwen 3.5 4B', description: 'High quality. The best local option in the current lineup.' },
  { model: 'qwen3.5:2b', name: 'Qwen 3.5 2B', description: 'Balanced. Higher quality with modest requirements.' },
  { model: 'gemma3:4b', name: 'Gemma 3 4B', description: 'A good quality and speed trade-off. Needs about 3.5 GB of RAM.' },
  { model: 'gemma3:1b', name: 'Gemma 3 1B', description: 'The fastest. Runs on any hardware with about 1 GB of RAM.' },
];

/** The language models onboarding offers for outcomes. */
export const SUMMARY_OPTIONS: readonly SummaryOption[] = SUMMARY_MODELS.map((option) => ({
  ...option,
  sizeMb: getSummaryModelSizeMb(option.model),
}));

/** The option for what is selected; a model this list does not know still gets a row. */
export function engineOption(provider: TranscriptProvider, model: string): EngineOption {
  const found = ENGINE_OPTIONS.find((option) => option.provider === provider && option.model === model);
  if (found) return found;
  const fallback = ENGINE_OPTIONS.find((option) => option.provider === provider) ?? ENGINE_OPTIONS[0];
  return { ...fallback, model, name: model };
}

export function summaryOption(model: string): SummaryOption {
  return SUMMARY_OPTIONS.find((option) => option.model === model) ?? { model, name: model, description: '', sizeMb: getSummaryModelSizeMb(model) };
}

/** Picker values carry the provider too: two providers can share a model name. */
export function engineValue(option: Pick<EngineOption, 'provider' | 'model'>): string {
  return `${option.provider}::${option.model}`;
}

export function parseEngineValue(value: string): { provider: TranscriptProvider; model: string } | null {
  const [provider, ...rest] = value.split('::');
  const model = rest.join('::');
  if ((provider !== 'parakeet' && provider !== 'localWhisper') || !model) return null;
  return { provider, model };
}

/** "670 MB" under a gigabyte, else "2.3 GB". Zero (unknown) is an empty string. */
export function formatMb(mb: number): string {
  if (mb <= 0) return '';
  if (mb < 1000) return `${Math.round(mb)} MB`;
  return `${(mb / 1000).toFixed(1)} GB`;
}

// --- Install ----------------------------------------------------------------------------

/** Where one model stands. `skipped` is an outcome model the person chose to set up later. */
export type PartStatus = 'idle' | 'downloading' | 'ready' | 'failed' | 'skipped';

export type InstallPhase = 'idle' | 'downloading' | 'speech-ready' | 'ready' | 'failed';

export interface InstallState {
  /** The person pressed Download (or downloads were already running when the screen opened). */
  started: boolean;
  speech: PartStatus;
  outcome: PartStatus;
}

/**
 * The screen's phase. Skjald opens once the speech model is in; the language model may still
 * be arriving then (`speech-ready`). A failed outcome model never blocks: it is retried from
 * its own row or set up later in Settings.
 */
export function installPhase({ started, speech, outcome }: InstallState): InstallPhase {
  if (speech === 'failed') return 'failed';
  if (speech === 'ready') return outcome === 'ready' || outcome === 'skipped' ? 'ready' : 'speech-ready';
  return started ? 'downloading' : 'idle';
}

export function installTitle(phase: InstallPhase, device: DeviceKind): string {
  switch (phase) {
    case 'idle':
    case 'downloading':
    case 'speech-ready':
      return `Getting the model onto your ${firstRunDeviceWord(device)}.`;
    case 'failed':
      return 'The download stopped.';
    case 'ready':
      return 'Ready. Everything runs here.';
  }
}

export function installBody(phase: InstallPhase, device: DeviceKind, outcome: PartStatus): string {
  const name = firstRunDeviceName(device);
  const withOutcome = outcome !== 'skipped';
  switch (phase) {
    case 'idle':
      return `One download. After this, every meeting is transcribed on this ${firstRunDeviceWord(device)}, offline, for free.`;
    case 'downloading':
      return withOutcome
        ? 'Skjald opens the moment the speech model is in place. The language model keeps downloading in the background.'
        : 'Skjald opens the moment the speech model is in place.';
    case 'speech-ready':
      return outcome === 'failed'
        ? 'The speech model is in place, so you can open Skjald now. The language model did not finish; try it again below or set it up later in Settings.'
        : 'The speech model is in place, so you can open Skjald now. The language model keeps downloading in the background.';
    case 'failed':
      return 'The speech model did not finish downloading. Check the connection and try again.';
    case 'ready':
      return withOutcome
        ? `Both models live on this ${name} now. Turn the network off for good if you like; transcription and outcomes do not need it.`
        : `The speech model lives on this ${name} now. Turn the network off for good if you like; transcription does not need it.`;
  }
}

export function installStage(phase: InstallPhase): string {
  switch (phase) {
    case 'idle':
      return 'Not started';
    case 'downloading':
      return 'Downloading';
    case 'speech-ready':
      return 'Speech model ready';
    case 'failed':
      return 'Stopped';
    case 'ready':
      return 'On this device';
  }
}

export interface InstallPart {
  mb: number;
  /** 0 to 100 as the core reports it. */
  percent: number;
  status: PartStatus;
}

const clampPercent = (value: number) => Math.max(0, Math.min(100, Number.isFinite(value) ? value : 0));

/** Megabytes fetched so far, from each model's share; a ready model counts in full. */
export function downloadedMb(parts: readonly InstallPart[]): number {
  return parts.reduce((sum, part) => {
    if (part.status === 'skipped') return sum;
    return sum + (part.mb * (part.status === 'ready' ? 100 : clampPercent(part.percent))) / 100;
  }, 0);
}

export function totalMb(parts: readonly InstallPart[]): number {
  return parts.reduce((sum, part) => (part.status === 'skipped' ? sum : sum + part.mb), 0);
}

/** One percentage for the bar: the models weighted by size. */
export function overallPercent(parts: readonly InstallPart[]): number {
  const total = totalMb(parts);
  if (total <= 0) return 0;
  return Math.round((downloadedMb(parts) / total) * 100);
}

export function installSize(phase: InstallPhase, parts: readonly InstallPart[]): string {
  const total = formatMb(totalMb(parts));
  switch (phase) {
    case 'idle':
      return total;
    case 'ready':
      return total ? `${total} on disk` : '';
    default:
      return total ? `${formatMb(downloadedMb(parts)) || '0 MB'} of ${total}` : '';
  }
}

export interface InstallButton {
  label: string;
  action: 'start' | 'wait' | 'open' | 'retry';
}

export function installButton(phase: InstallPhase, percent: number): InstallButton {
  switch (phase) {
    case 'idle':
      return { label: 'Download and continue', action: 'start' };
    case 'downloading':
      return { label: `Downloading · ${clampPercent(percent)}%`, action: 'wait' };
    case 'failed':
      return { label: 'Try again', action: 'retry' };
    case 'speech-ready':
    case 'ready':
      return { label: 'Open Skjald', action: 'open' };
  }
}

/** The two rows' names on the download screen (prototype: Transcriber, Writer). */
export const PART_NAMES = { speech: 'Transcriber', outcome: 'Writer' } as const;

/** The right-hand label of a model's row: "Installed", "62%", "Waiting". */
export function partLabel(_kind: 'speech' | 'outcome', part: InstallPart): string {
  switch (part.status) {
    case 'ready':
      return 'Installed';
    case 'failed':
      return 'Failed';
    case 'skipped':
      return 'Set up later';
    case 'downloading':
      return `${Math.round(clampPercent(part.percent))}%`;
    case 'idle':
      return 'Waiting';
  }
}

/** The line under the rows. (The prototype's "Only on Wi-Fi" switch is not built: no download setting.) */
export const RECORD_MEANWHILE = 'You can record meanwhile. They queue and get written up when the model lands.';

// --- Empty Home -------------------------------------------------------------------------

/** v5 has one line for an empty Home; Record and Import are already on screen. */
export const EMPTY_HOME = {
  line: 'Nothing yet. Press Record when you are ready.',
  title: 'Nothing yet.',
  /** v5.1 empty state: says what is missing, why that is fine, and the one next step. */
  body: (device: string) =>
    `Press Record when you are ready. Meetings you record appear here, on this ${device}.`,
} as const;

// --- Empty states (v5.1) ----------------------------------------------------------------

/**
 * "Nothing here yet": each says what is missing, why that is fine and offers one next step.
 * The prototype's copy; "on the phone" becomes the device's own word. Connections are Google and
 * Outlook only, so "Turn on Calendar" leads to where those are connected.
 */
export const EMPTY_STATES = {
  calendar: {
    title: 'Your calendar is off.',
    body: (device: string) =>
      `Turn it on to see today’s meetings and get a reminder before they start. Events stay on the ${device}.`,
    action: 'Turn on Calendar',
    dismiss: 'Not now',
  },
  microphone: {
    title: 'Skjald cannot hear the room.',
    body: 'Microphone access is off. Turn it on in Settings, then come back. Your meetings are safe.',
    action: 'Open Settings',
    alternative: 'Import a recording instead',
  },
} as const;
