/**
 * Skjald Cloud mode: the pure rules (error classes, usage wording, the failure screens' copy).
 * Free of React and Tauri so they can be tested on their own. The numbers come from the core's
 * `api_cloud_status`; the error strings are the Rust `Display` text of a failed cloud call.
 */

export type CloudErrorKind = 'no_plan' | 'quota' | 'capacity' | 'rate_limited' | 'offline' | 'other';

/**
 * Which kind of failure a cloud error message is. The core sends text, not codes, so this
 * matches the recognisable phrases (case-insensitive). Order matters: "quota" is checked before
 * "plan" because a quota message may mention the plan.
 */
export function classifyCloudError(message: string | null | undefined): CloudErrorKind {
  const text = (message ?? '').toLowerCase();
  if (!text) return 'other';
  // The exact sentences of `CloudError`'s Display in src-tauri/src/cloud_processing.rs come
  // first: "needs a plan. Your free trial hours are used up" contains "used up", which the
  // looser patterns below would read as an exhausted quota.
  if (text.includes('needs a plan')) return 'no_plan';
  if (text.includes('hours for this month are used up')) return 'quota';
  if (text.includes('is full for today')) return 'capacity';
  if (text.includes('asked us to wait')) return 'rate_limited';
  if (/quota|limit reached|hours? (used|included)|used (all|up)|exhausted|out of (hours|time)|402|insufficient/.test(text)) {
    return 'quota';
  }
  if (/no (active )?(plan|subscription|entitlement)|not subscribed|subscription (required|expired|has expired)|needs skjald cloud|requires skjald cloud|plan (required|expired)|entitlement|403/.test(text)) {
    return 'no_plan';
  }
  if (/rate.?limit|too many requests|429|slow down/.test(text)) return 'rate_limited';
  if (/busy|capacity|overloaded|unavailable|503|try again in a (few )?(minutes|moment)/.test(text)) return 'capacity';
  if (/offline|no internet|network|connection|could not reach|unreachable|timed? ?out|dns|failed to connect/.test(text)) {
    return 'offline';
  }
  return 'other';
}

export interface CloudUsage {
  audioSeconds: number;
  limitSeconds: number;
  /** ISO 8601. */
  periodStart: string;
  /** ISO 8601. */
  periodEnd: string;
}

/** `api_cloud_status`, camelCase. */
export interface CloudStatus {
  connected: boolean;
  stale: boolean;
  plan: 'cloud' | 'none';
  usage: CloudUsage | null;
  trialSecondsLeft: number | null;
  /** Where this install talks to, and what kind of token it holds: for the developer panel. */
  serviceUrl?: string | null;
  tokenKind?: 'install' | 'static' | null;
  installId?: string | null;
  error?: string | null;
}

/** "3.5 h" / "42 min": audio time, whole minutes under an hour, one decimal over. */
export function formatAudioTime(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  if (s < 3600) return `${Math.round(s / 60)} min`;
  const hours = Math.round((s / 3600) * 10) / 10;
  return `${Number.isInteger(hours) ? hours : hours.toFixed(1)} h`;
}

/** "3.5 of 10 h" for the usage row's value. */
export function usageValue(usage: CloudUsage): string {
  const limit = formatAudioTime(usage.limitSeconds);
  const used = formatAudioTime(usage.audioSeconds);
  return `${used} of ${limit}`;
}

/** 0..1 for the bar; 0 when there is no limit. */
export function usageFraction(usage: CloudUsage | null): number {
  if (!usage || usage.limitSeconds <= 0) return 0;
  return Math.min(1, Math.max(0, usage.audioSeconds / usage.limitSeconds));
}

const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];

/** "1 November" for an ISO instant (local day); empty when unreadable. */
export function formatPeriodDay(iso: string | null | undefined): string {
  if (!iso) return '';
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return '';
  return `${at.getDate()} ${MONTHS[at.getMonth()]}`;
}

/** The note under the usage bar: when it resets, or that the hours are used. */
export function usageNote(usage: CloudUsage): string {
  const resets = formatPeriodDay(usage.periodEnd);
  const left = Math.max(0, usage.limitSeconds - usage.audioSeconds);
  if (left <= 0) return resets ? `All hours used. They come back on ${resets}.` : 'All hours used this period.';
  return resets ? `${formatAudioTime(left)} left. Resets on ${resets}.` : `${formatAudioTime(left)} left this period.`;
}

/** "12 min of free cloud time left" while a trial runs; null when there is none. */
export function trialLine(trialSecondsLeft: number | null | undefined): string | null {
  if (trialSecondsLeft == null || trialSecondsLeft <= 0) return null;
  return `${formatAudioTime(trialSecondsLeft)} of free cloud time left`;
}

/** What the Skjald Cloud plan row says about the connection. */
export function cloudConnectionLine(status: CloudStatus | null): string {
  if (!status || !status.connected) return 'Not connected';
  if (status.stale) return 'Connected, usage may be out of date';
  return status.plan === 'cloud' ? 'Skjald Cloud is on' : 'Connected, no plan';
}

/** Where a recording is when `cloud` is chosen. */
export type CloudStage = 'uploading' | 'transcribing' | 'writing';

export const CLOUD_STAGE_LINES: Record<CloudStage, string> = {
  uploading: 'Sending the recording…',
  transcribing: 'Listening back in the cloud…',
  writing: 'Writing it up…',
};

/** "Uploading 42%" caption from bytes; null when the total is unknown (indeterminate). */
export function uploadProgress(sent: number | null | undefined, total: number | null | undefined): number | null {
  if (sent == null || total == null || total <= 0) return null;
  return Math.min(1, Math.max(0, sent / total));
}

export type CloudFailureAction = 'buy' | 'wait' | 'retry' | 'keep';

export interface CloudFailureCopy {
  title: string;
  body: string;
  /** The primary action. The glass one beside it is always "Keep the recording and try later". */
  primary: { action: CloudFailureAction; label: string } | null;
}

/** The failure screen per class. `resets` is the period's last day ("1 November") when known. */
export function cloudFailureCopy(kind: CloudErrorKind, resets = ''): CloudFailureCopy {
  switch (kind) {
    case 'no_plan':
      return {
        title: 'Cloud processing needs Skjald Cloud.',
        body: 'Your recording is kept. Start or renew the plan, then it can be written up.',
        primary: { action: 'buy', label: 'Start Skjald Cloud' },
      };
    case 'quota':
      return {
        title: 'This period’s cloud hours are used.',
        body: `Your recording is kept. ${resets ? `The hours come back on ${resets}.` : 'The hours come back when the period resets.'}`,
        primary: { action: 'wait', label: 'Keep it for later' },
      };
    case 'capacity':
      return {
        title: 'The cloud is busy right now.',
        body: 'Your recording is kept. Try again in a few minutes.',
        primary: { action: 'retry', label: 'Try again' },
      };
    case 'rate_limited':
      return {
        title: 'Too many requests at once.',
        body: 'Your recording is kept. Wait a minute, then try again.',
        primary: { action: 'retry', label: 'Try again' },
      };
    case 'offline':
      return {
        title: 'No connection to the cloud.',
        body: 'Your recording is kept. Try again when you are online.',
        primary: { action: 'retry', label: 'Try again' },
      };
    default:
      return {
        title: 'The cloud could not write it up.',
        body: 'Your recording is kept.',
        primary: { action: 'retry', label: 'Try again' },
      };
  }
}

/** The calm line on the recording screen in cloud mode (no live transcript). */
export const CLOUD_RECORDING_LINE = 'Recording. It is written up after you stop, in the cloud.';

/** True when a message from a failed call is cloud-shaped enough to use the cloud failure screen. */
export function isCloudProcessing(effective: string | null | undefined): boolean {
  return effective === 'cloud';
}

/**
 * Which stage a cloud run is in, from what the core reports. `uploadFraction` comes from the
 * optional `cloud-upload-progress` event (null: no event seen). While nothing says otherwise the
 * recording is being sent; once the transcript covers the audio the outcome is being written.
 */
export function cloudStageFor(input: {
  uploadFraction: number | null;
  transcribedUntil: number | null;
  audioDuration: number | null;
  sawTranscript: boolean;
}): CloudStage {
  const { uploadFraction, transcribedUntil, audioDuration, sawTranscript } = input;
  const covered =
    audioDuration != null && audioDuration > 0 && transcribedUntil != null && transcribedUntil >= audioDuration - 1;
  if (covered) return 'writing';
  if (sawTranscript || (transcribedUntil ?? 0) > 0) return 'transcribing';
  if (uploadFraction != null && uploadFraction >= 1) return 'transcribing';
  return 'uploading';
}

/** "Sending the recording… 42%" when the size is known. */
export function cloudStageText(stage: CloudStage, uploadFraction: number | null): string {
  const base = CLOUD_STAGE_LINES[stage];
  if (stage !== 'uploading' || uploadFraction == null) return base;
  return `${base.replace('…', '')} ${Math.round(uploadFraction * 100)}%`;
}

/** One line for the developer panel: what this install is connected to and as what. */
export function cloudDevLine(status: CloudStatus | null | undefined): string {
  if (!status) return 'Not read yet';
  if (!status.connected) return status.error ? `Not connected: ${status.error}` : 'Not connected';
  const kind = status.tokenKind === 'static' ? 'beta key' : 'install';
  const where = status.serviceUrl ? ` at ${status.serviceUrl.replace(/^https?:\/\//, '')}` : '';
  const id = status.installId ? `, ${status.installId.slice(0, 8)}` : '';
  return `${status.stale ? 'Offline, last known: ' : ''}${kind}${id}, plan ${status.plan ?? 'unknown'}${where}`;
}
