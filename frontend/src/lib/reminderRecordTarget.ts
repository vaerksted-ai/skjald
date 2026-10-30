/**
 * Which meeting a "Record" tap is for.
 *
 * A reminder notification (iOS local notification, or the Home "Today" Record pill) is about one
 * calendar event. Record used to start an anonymous recording; now the notification carries what
 * Record needs - the event's id and source, its title, its start and the other attendees' names -
 * in the notification's `extra` data, and the Record handler resolves it into start options
 * (the meeting title, the calendar link kept on the session, the consent participants).
 *
 * Pure: no plugin, no clock. The Swift twin (`ReminderPlanner.swift`, `ReminderExtra`) builds the
 * identical keys for reminders the native background refresh schedules; keep the two in step.
 *
 * The notification plugin's `extra` is `[String: String]` natively, so every value is a string and
 * the attendee list is a JSON-encoded array. It stays small: at most `REMINDER_MAX_ATTENDEES`
 * names, each cut to `REMINDER_NAME_MAX` characters, and the title cut to `REMINDER_TITLE_MAX`.
 */

/** Where a calendar event came from. */
export type EventSource = 'apple' | 'google' | 'microsoft';

export const EVENT_SOURCES: readonly EventSource[] = ['apple', 'google', 'microsoft'];

export const REMINDER_MAX_ATTENDEES = 8;
export const REMINDER_NAME_MAX = 40;
export const REMINDER_TITLE_MAX = 120;

/** What Record needs to know about the meeting. */
export interface RecordTarget {
  /** The provider's event id; null when the event had none (then nothing is linked). */
  id: string | null;
  source: EventSource | null;
  title: string;
  /** ISO 8601, whole seconds. */
  start: string;
  /** The other attendees' names (the person themself is not in it), capped. */
  attendees: string[];
}

/** What a recording started for a meeting is given. */
export interface RecordingStartOptions {
  /** The meeting's title, or the usual default when the event had none. */
  title: string;
  /** The calendar event to remember on the session, or null. */
  calendarEvent: { id: string; source: EventSource } | null;
  /** Who to pre-fill on the consent screen. */
  attendees: string[];
}

export function isEventSource(value: unknown): value is EventSource {
  return typeof value === 'string' && (EVENT_SOURCES as readonly string[]).includes(value);
}

/** Cuts to `max` Unicode code points (the Swift port cuts by unicode scalars, so they agree). */
function clip(text: string, max: number): string {
  const points = Array.from(text);
  return points.length <= max ? text : points.slice(0, max).join('');
}

/** Trimmed, non-empty, clipped, at most `REMINDER_MAX_ATTENDEES`. */
export function capAttendees(names: readonly string[] | undefined | null): string[] {
  const kept: string[] = [];
  for (const raw of names ?? []) {
    if (typeof raw !== 'string') continue;
    const name = clip(raw.trim(), REMINDER_NAME_MAX).trim();
    if (!name) continue;
    kept.push(name);
    if (kept.length >= REMINDER_MAX_ATTENDEES) break;
  }
  return kept;
}

/** ISO 8601 UTC with whole seconds ("2026-10-01T09:00:00Z"): what `ISO8601DateFormatter` writes. */
export function isoWholeSeconds(date: Date): string {
  return new Date(Math.floor(date.getTime() / 1000) * 1000).toISOString().replace('.000Z', 'Z');
}

/**
 * The notification's `extra`: `meetingLink` (unchanged from before) plus the record target.
 * `eventId` and `source` are left out when the event has no identity.
 */
export function buildReminderExtra(input: {
  meetingLink: string | null;
  id?: string | null;
  source?: EventSource | null;
  title: string;
  start: Date;
  attendees?: readonly string[];
}): Record<string, string> {
  const extra: Record<string, string> = { meetingLink: input.meetingLink ?? '' };
  const id = (input.id ?? '').trim();
  if (id && isEventSource(input.source)) {
    extra.eventId = id;
    extra.source = input.source;
  }
  extra.title = clip(input.title.trim(), REMINDER_TITLE_MAX);
  extra.start = isoWholeSeconds(input.start);
  extra.attendees = JSON.stringify(capAttendees(input.attendees));
  return extra;
}

/**
 * The record target a tapped reminder carries, or null for a reminder without one (scheduled by
 * an older build, or an unrelated notification). Tolerant of anything the native layer hands back.
 */
export function parseReminderExtra(extra: Record<string, unknown> | null | undefined): RecordTarget | null {
  if (!extra) return null;
  const title = typeof extra.title === 'string' ? extra.title.trim() : '';
  if (!title) return null;
  const id = typeof extra.eventId === 'string' && extra.eventId.trim() ? extra.eventId.trim() : null;
  const source = isEventSource(extra.source) ? extra.source : null;
  let attendees: string[] = [];
  if (typeof extra.attendees === 'string') {
    try {
      const parsed: unknown = JSON.parse(extra.attendees);
      if (Array.isArray(parsed)) attendees = capAttendees(parsed.filter((n): n is string => typeof n === 'string'));
    } catch {
      /* not a list: no attendees */
    }
  }
  const start = typeof extra.start === 'string' ? extra.start : '';
  return { id: id && source ? id : null, source: id && source ? source : null, title, start, attendees };
}

/** A calendar event as `UpcomingCalendarEvent` has it (only what this needs). */
export interface RecordableEvent {
  id?: string;
  source?: EventSource;
  summary: string;
  start: string;
  end?: string;
  attendees: string[];
}

/** A meeting that began up to this long ago, or starts within `EARLY_MS`, is the one being recorded. */
const EARLY_MS = 10 * 60_000;
const ALL_DAY_MS = 20 * 60 * 60_000;

/**
 * The calendar event a Record pressed by hand most likely belongs to: running now or starting within
 * ten minutes, never an all-day entry, and with several the one that started last. Null when none.
 */
export function pickEventForNow(events: readonly RecordableEvent[], now: number = Date.now()): RecordableEvent | null {
  let best: { event: RecordableEvent; start: number } | null = null;
  for (const event of events) {
    const start = Date.parse(event.start);
    const end = event.end ? Date.parse(event.end) : NaN;
    if (!Number.isFinite(start) || !Number.isFinite(end)) continue;
    if (end - start >= ALL_DAY_MS || end <= now || start > now + EARLY_MS) continue;
    if (!best || start > best.start) best = { event, start };
  }
  return best?.event ?? null;
}

/** The Home "Today" row's Record: the same target a reminder would carry. */
export function targetFromEvent(event: RecordableEvent): RecordTarget {
  const id = (event.id ?? '').trim();
  const known = id && isEventSource(event.source);
  return {
    id: known ? id : null,
    source: known ? (event.source as EventSource) : null,
    title: clip(event.summary.trim(), REMINDER_TITLE_MAX),
    start: event.start,
    attendees: capAttendees(event.attendees),
  };
}

/** Event -> recording start options. `fallbackTitle` is the usual "Meeting - Oct 1, 09:00" default. */
export function recordingStartOptions(target: RecordTarget | null | undefined, fallbackTitle: string): RecordingStartOptions {
  if (!target) return { title: fallbackTitle, calendarEvent: null, attendees: [] };
  return {
    title: target.title.trim() || fallbackTitle,
    calendarEvent: target.id && target.source ? { id: target.id, source: target.source } : null,
    attendees: target.attendees,
  };
}

/**
 * The target for the *next* recording start. Whoever asks Record to start for a meeting (the
 * notification handler, the Home pill) sets it, and the start path - which may run after a
 * navigation, or after the app finished launching - takes it exactly once. A target older than
 * `PENDING_TTL_MS` is dropped: a Record that never started must not title a later, unrelated take.
 */
export const PENDING_TTL_MS = 2 * 60_000;

let pending: { target: RecordTarget; at: number } | null = null;

export const nextRecordingTarget = {
  set(target: RecordTarget | null, now: number = Date.now()): void {
    pending = target ? { target, at: now } : null;
  },
  /** Consumes it. */
  take(now: number = Date.now()): RecordTarget | null {
    const held = pending;
    pending = null;
    return held && now - held.at <= PENDING_TTL_MS ? held.target : null;
  },
  /** Without consuming. */
  peek(now: number = Date.now()): RecordTarget | null {
    return pending && now - pending.at <= PENDING_TTL_MS ? pending.target : null;
  },
};
