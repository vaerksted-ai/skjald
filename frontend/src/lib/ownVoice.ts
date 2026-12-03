import type { DeviceKind } from '../hooks/usePlatform';

/**
 * Teaching Skjald your own voice (first run and Settings > Privacy > Voices). The copy is here so it is one
 * place to review; the screens are components/onboarding/shared/OwnVoiceRecorder.
 */

/** Seconds the microphone listens. The core needs 8 of speech; the rest is slack for a slow start. */
export const OWN_VOICE_SECONDS = 12;

/** What the person reads. Plain, a few sentences, no names, so it works in any accent. */
export const OWN_VOICE_PROMPT_DA =
  'Godmorgen, alle sammen. Tak fordi I har afsat tid i dag. Jeg vil gerne starte med et hurtigt overblik over, hvor vi står, ' +
  'så høre hvad der står i vejen for jer, og slutte af med, hvem der gør hvad inden fredag.';

/** The reading text in the person's language: Danish when the app or system is Danish, else English. */
export function ownVoicePrompt(language: string | undefined = typeof navigator === 'undefined' ? undefined : navigator.language): string {
  return language?.toLowerCase().startsWith('da') ? OWN_VOICE_PROMPT_DA : OWN_VOICE_PROMPT;
}

export const OWN_VOICE_PROMPT =
  'Good morning, everyone. Thanks for making time today. I would like to start with a quick look at where we are, ' +
  'then hear what is blocking you, and finish with who does what before Friday.';

/** Only where the recording is made in Rust (the desktop apps). The native phone app has its own screen. */
export function ownVoiceAvailable(device: DeviceKind): boolean {
  return device === 'mac' || device === 'other';
}

export const OWN_VOICE_COPY = {
  title: 'Teach Skjald your voice.',
  body: 'Read the lines below out loud. Skjald keeps a voice print on this computer, so in meetings where the microphone hears everyone it knows which voice is yours and calls it "Me". The recording itself is not kept.',
  start: 'Start',
  listening: 'Listening… keep reading',
  saving: 'Saving…',
  done: 'Done. Skjald will recognise you.',
  again: 'Record again',
  skip: 'Not now',
  next: 'Continue',
  settingsTitle: 'My voice',
  settingsOn: 'Skjald recognises you as "Me" in meetings.',
  settingsOff: 'Not taught yet. Meetings can still tell you from others by the microphone.',
  settingsAction: 'Record my voice',
  settingsRedo: 'Add another recording (another language, say)',
  settingsRemove: 'Remove',
} as const;
