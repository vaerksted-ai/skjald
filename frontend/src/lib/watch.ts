/**
 * Apple Watch, the web side's pure rules: what Settings > Apple Watch says, when it shows, and
 * the answer the phone gives the watch's consent card. The core is `src-tauri/src/watch_capture.rs`.
 */

/** `watch_status`. */
export interface WatchStatus {
  /** False off iOS: there is no watch to talk to. */
  supported: boolean;
  paired: boolean;
  /** The Skjald watch app is installed on the paired watch. */
  installed: boolean;
  /** The watch app is running and in range now. */
  reachable: boolean;
  /** Recordings waiting to be sent (on the watch, plus received here and not imported yet). */
  queueCount: number;
  queueBytes: number;
}

/** `get_watch_settings` / `set_watch_settings`. */
export interface WatchSettings {
  /** With Process on Cloud, a watch with Wi-Fi or cellular uploads without the phone. */
  uploadFromWatch: boolean;
  /** Show the Calendar reminder (Record / Not now) on the watch. */
  showReminders: boolean;
}

export const NO_WATCH: WatchStatus = {
  supported: false,
  paired: false,
  installed: false,
  reachable: false,
  queueCount: 0,
  queueBytes: 0,
};

/** The Apple Watch group is shown only when a watch is paired (design: "shown only when paired"). */
export function showWatchSection(status: WatchStatus | null): boolean {
  return !!status && status.supported && status.paired;
}

function megabytes(bytes: number): string {
  return `${(bytes / 1_048_576).toFixed(1)} MB`;
}

/** "Paired" / "Skjald is not installed": the Status row's value. */
export function watchStatusValue(status: WatchStatus): string {
  if (!status.paired) return 'Not paired';
  return status.installed ? 'Paired' : 'Not installed';
}

/** The Status row's description: where the watch is and what waits on it. `undefined` when there is nothing to add. */
export function watchStatusDetail(status: WatchStatus): string | undefined {
  if (!status.paired) return undefined;
  if (!status.installed) return 'Open the Watch app on this phone and install Skjald.';
  const parts = [status.reachable ? 'In range.' : 'Not in range. Recordings wait on the watch.'];
  if (status.queueCount > 0) {
    const n = status.queueCount;
    parts.push(`${n} ${n === 1 ? 'recording' : 'recordings'} waiting${status.queueBytes > 0 ? `, ${megabytes(status.queueBytes)}` : ''}.`);
  }
  return parts.join(' ');
}

export interface CardPerson {
  name: string;
  agreed: boolean;
}

/** "2 of 3 agreed" for the watch: `null` when nobody is on the card, which the watch never starts on. */
export function consentTally(people: readonly CardPerson[]): { agreed: number; total: number } | null {
  if (!people.length) return null;
  return { agreed: people.filter((p) => p.agreed).length, total: people.length };
}

/** Everyone on a non-empty card agreed: what lets the watch start. */
export function everyoneAgreed(people: readonly CardPerson[]): boolean {
  const tally = consentTally(people);
  return !!tally && tally.agreed === tally.total;
}

/** The soonest event that has not started yet (or started within the last five minutes). */
export function nextMeetingOf<T extends { summary: string; start: string; location: string | null }>(
  events: readonly T[],
  nowMs: number,
): { title: string; startMs: number; place: string } | null {
  let best: { title: string; startMs: number; place: string } | null = null;
  for (const event of events) {
    const startMs = Date.parse(event.start);
    if (!Number.isFinite(startMs) || startMs < nowMs - 5 * 60_000) continue;
    if (!best || startMs < best.startMs) best = { title: event.summary, startMs, place: event.location ?? '' };
  }
  return best;
}
