import { format } from 'date-fns';
import type { RetentionPeriod } from '@/services/sessionService';
import type { TimelineSession } from '@/lib/timeline';

/**
 * Privacy & data > Keep & delete and Legal holds: the wording and the small
 * calculations, pure so they can be tested without a DOM. The copy is the
 * prototype's (`privacy`); the numbers are what `retention.rs` reports.
 */

/** The four chips, in the design's order. `RetentionPeriod` is the Rust `Period` as serialised. */
export const RETENTION_OPTIONS: readonly { value: RetentionPeriod; label: string }[] = [
  { value: '7d', label: '7 days' },
  { value: '30d', label: '30 days' },
  { value: '90d', label: '90 days' },
  { value: 'keep', label: 'Keep' },
];

const PERIODS: readonly string[] = RETENTION_OPTIONS.map((o) => o.value);

/** A chip's value back to a period; null for anything the backend does not know. */
export function parseRetentionPeriod(value: string): RetentionPeriod | null {
  return PERIODS.includes(value) ? (value as RetentionPeriod) : null;
}

function periodLabel(period: RetentionPeriod): string {
  return RETENTION_OPTIONS.find((o) => o.value === period)?.label ?? period;
}

export function plural(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "12 August": the day a scheduled deletion happens, or a hold began. */
export function dayLabel(iso: string): string {
  return format(new Date(iso), 'd MMMM');
}

interface NextInput {
  audio: RetentionPeriod;
  text: RetentionPeriod;
  nextCount: number;
  nextDate: string | null;
}

/**
 * The "Next" row. Prototype: "3 recordings go on 12 August; transcripts are
 * kept. Sessions on hold are skipped." Here the count and the day are the
 * schedule's own, and the wording also covers a schedule with nothing due yet.
 */
export function nextLine({ audio, text, nextCount, nextDate }: NextInput): string {
  if (audio === 'keep' && text === 'keep') {
    return 'Nothing is scheduled. Everything stays until you delete it.';
  }
  const transcripts =
    text === 'keep' ? 'transcripts are kept.' : `transcripts after ${periodLabel(text).toLowerCase()}.`;
  let recordings: string;
  if (audio === 'keep') recordings = 'Recordings are kept';
  else if (nextCount > 0 && nextDate) {
    recordings = `${plural(nextCount, 'recording', 'recordings')} ${nextCount === 1 ? 'goes' : 'go'} on ${dayLabel(nextDate)}`;
  } else recordings = 'No recording is due yet';
  return `${recordings}; ${transcripts} Sessions on hold are skipped.`;
}

/** What a shorter schedule would delete at once (`api_preview_retention`). */
export interface RetentionImpact {
  /** Sessions whose transcript and outcome go, with their audio. */
  sessions: number;
  /** Further sessions that only lose their recording. */
  recordings: number;
}

export function hasImpact({ sessions, recordings }: RetentionImpact): boolean {
  return sessions > 0 || recordings > 0;
}

/** "Delete 12 sessions and 3 recordings now?" */
export function impactHeading({ sessions, recordings }: RetentionImpact): string {
  const parts = [
    sessions > 0 ? plural(sessions, 'session', 'sessions') : null,
    recordings > 0 ? plural(recordings, 'recording', 'recordings') : null,
  ].filter((part): part is string => part !== null);
  return `Delete ${parts.join(' and ')} now?`;
}

export const IMPACT_BODY =
  'This happens now and cannot be undone. Sessions on hold are skipped. Anything already sent stays where it went.';

/** "Delete every recording?" (Free up). */
export const FREE_UP_HEADING = 'Delete every recording?';
export const FREE_UP_BODY = 'Transcripts, outcomes and notes stay. Sessions on hold keep their recording.';

/** "1.4 GB" or "312 MB" (at least 1 MB). */
export function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  return `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;
}

/** "12 sessions · 1.4 GB" */
export function storageLine({ sessions, bytes }: { sessions: number; bytes: number }): string {
  return `${plural(sessions, 'session', 'sessions')} · ${formatBytes(bytes)}`;
}

/** `api_get_storage`. */
export interface StorageView {
  sessions: number;
  bytes: number;
  audioBytes: number;
}

/** `api_get_retention`: the schedule, what goes next, and the hold list. */
export interface RetentionView {
  settings: { audio: RetentionPeriod; text: RetentionPeriod; deleteAudioAfterOutcome: boolean };
  nextCount: number;
  nextDate: string | null;
  /** Held sessions first, then the next few due (heldAt null), each with a Hold button. */
  holds: HoldItem[];
}

/** A row in the hold list. `heldAt` is RFC3339 when held; null when it follows the schedule. */
export interface HoldItem {
  id: string;
  title: string;
  heldAt: string | null;
}

/**
 * "Held since 28 July" or "Follows the schedule". The design adds a reason
 * ("· price dispute"); a hold stores only when it began, so there is none.
 */
export function holdDescription(hold: HoldItem): string {
  return hold.heldAt ? `Held since ${dayLabel(hold.heldAt)}` : 'Follows the schedule';
}

/** Sessions that could be put on hold and are not already in the list, newest first. */
export function holdCandidates(sessions: readonly TimelineSession[], listed: readonly HoldItem[]): TimelineSession[] {
  const shown = new Set(listed.map((h) => h.id));
  return sessions
    .filter((s) => !shown.has(s.id))
    .sort((a, b) => new Date(b.startedAt).getTime() - new Date(a.startedAt).getTime());
}
