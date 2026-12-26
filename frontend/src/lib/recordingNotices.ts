/**
 * The recovery states that can show while recording (design handoff v5.1, "Recovery states"):
 * storage almost full, hard to hear, two hours in. Crash recovery lives on Home and "upload
 * paused" has no upload path in this build, so neither is here. Copy is the prototype's.
 * Pure: the screen feeds in what the core reported.
 */

export type RecordingNoticeKind = 'storage' | 'noisy' | 'long' | 'deviceLoad';

export interface RecordingNotice {
  kind: RecordingNoticeKind;
  tag: string;
  title: string;
  body: string;
  /** The filled button. */
  primary: string;
  /** The glass button; null when the state has nothing to offer there. */
  secondary: string | null;
}

const MB = 1024 * 1024;
const GB = 1024 * MB;

/** Below this much free space the notice shows. */
export const STORAGE_LOW_BYTES = 500 * MB;
/** How much a minute of recording takes, rounded up: checkpoints are written while it runs. */
export const BYTES_PER_MINUTE = 6 * MB;
/** The notice asks for enough room to be comfortable again. */
const STORAGE_TARGET_BYTES = 2 * GB;
/** "Two hours in". */
export const LONG_RECORDING_SECONDS = 2 * 3600;
/** Lines at or under this confidence count as hard to hear (see `audio/transcription/confidence.rs`). */
export const LOW_CONFIDENCE = 0.5;
/** This many of the last `NOISY_WINDOW` spoken lines have to be low. */
export const NOISY_WINDOW = 4;
export const NOISY_LOW_LINES = 3;

export function storageLow(freeBytes: number | null | undefined): boolean {
  return typeof freeBytes === 'number' && freeBytes < STORAGE_LOW_BYTES;
}

/** "1.5", "2": one decimal, without a trailing ".0". */
function gigabytes(bytes: number): string {
  return (Math.round((bytes / GB) * 10) / 10).toString();
}

/** `device` is the word the app uses for this device ("phone", "Mac"). */
export function storageNotice(freeBytes: number, device: string): RecordingNotice {
  const minutes = Math.max(1, Math.floor(freeBytes / BYTES_PER_MINUTE));
  const toFree = Math.max(STORAGE_TARGET_BYTES - freeBytes, GB / 2);
  return {
    kind: 'storage',
    tag: 'Storage almost full',
    title: `About ${minutes} minutes left`,
    body: `Recording stops when the ${device} is full. Free up ${gigabytes(toFree)} GB, or move older audio off the ${device}.`,
    primary: 'Manage storage',
    secondary: 'Keep recording',
  };
}

/** Whether the last spoken lines were mostly ones the engine was unsure of. */
export function hardToHear(confidences: Array<number | null | undefined>): boolean {
  const known = confidences.filter((c): c is number => typeof c === 'number').slice(-NOISY_WINDOW);
  if (known.length < NOISY_WINDOW) return false;
  return known.filter((c) => c < LOW_CONFIDENCE).length >= NOISY_LOW_LINES;
}

export function noisyNotice(device: string): RecordingNotice {
  return {
    kind: 'noisy',
    tag: 'Hard to hear',
    title: 'The room is loud',
    body: `Move the ${device} closer to whoever is speaking. A larger model helps with hard audio.`,
    primary: 'Got it',
    // "Turn on larger model" needs Skjald Cloud's larger model, which does not exist yet.
    secondary: null,
  };
}

/** `batteryLevel` (0..1) is known only when the device reported it (iOS, when it is low). */
export function longNotice(batteryLevel: number | null, device: string): RecordingNotice {
  const battery = batteryLevel === null ? '' : `Battery is at ${Math.round(batteryLevel * 100)}%. `;
  return {
    kind: 'long',
    tag: 'Two hours in',
    title: 'Still recording',
    body: `${battery}Long recordings are saved in chunks, so nothing is lost if the ${device} dies.`,
    primary: 'Keep recording',
    secondary: 'Stop and save',
  };
}

export function longRecording(seconds: number): boolean {
  return seconds >= LONG_RECORDING_SECONDS;
}

/**
 * Hot (serious or critical thermal state) or in Low Power Mode. Twin of `RecordingNotices.deviceLoadNotice` in the
 * native app; the webview has no thermal reading yet, so nothing calls it.
 */
export function deviceLoadNotice(hot: boolean, device: string): RecordingNotice {
  return {
    kind: 'deviceLoad',
    tag: hot ? 'Running hot' : 'Low Power Mode',
    title: hot ? `The ${device} is hot` : 'Working a little slower',
    body: hot
      ? `Skjald is doing less so the ${device} can cool down. The audio is still being recorded, and the write-up waits until it has cooled.`
      : `Low Power Mode makes the ${device} slower. The audio is still being recorded, and the write-up waits until you turn it off.`,
    primary: 'Got it',
    secondary: null,
  };
}
