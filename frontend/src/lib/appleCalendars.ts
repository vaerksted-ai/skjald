/**
 * Which Apple calendars count (EventKit, iOS and Mac). Pure logic, mirrored in Rust
 * (`src-tauri/src/eventkit.rs`) and Swift (`EventKitReader.swift`, `CalendarSelection`); keep the
 * three in step.
 *
 * The person's choice is stored as an explicit override map `{ [calendarId]: true | false }`
 * (preference `apple_calendar_overrides`). A calendar with no override follows its kind: a
 * subscribed calendar (sports, TV, holidays) and the birthdays calendar are off by default,
 * everything else is on. An explicit choice always wins, so a calendar added later defaults
 * sensibly and a calendar the person turned on stays on.
 */

export type AppleCalendarKind = 'local' | 'caldav' | 'exchange' | 'subscription' | 'birthday';

export interface AppleCalendar {
  /** EKCalendar.calendarIdentifier. */
  id: string;
  title: string;
  /** The account the calendar belongs to ("iCloud", "Gmail"); empty when EventKit gives none. */
  sourceTitle: string;
  kind: AppleCalendarKind;
  allowsWrites?: boolean;
  /** Effective: the override if there is one, else the kind's default. */
  included: boolean;
}

export type CalendarOverrides = Record<string, boolean>;

/** Kinds that are not meetings to be reminded of, so they start off. */
export function defaultIncluded(kind: AppleCalendarKind | string): boolean {
  return kind !== 'subscription' && kind !== 'birthday';
}

export function resolveIncluded(kind: AppleCalendarKind | string, override: boolean | undefined | null): boolean {
  return typeof override === 'boolean' ? override : defaultIncluded(kind);
}

/** The short note under a calendar that is off by default; `null` for the rest. */
export function calendarNote(kind: AppleCalendarKind | string): string | null {
  if (kind === 'subscription') return 'Subscribed. Off by default.';
  if (kind === 'birthday') return 'Birthdays. Off by default.';
  return null;
}

export interface CalendarGroup {
  source: string;
  calendars: AppleCalendar[];
}

/** Heading used for calendars whose account EventKit does not name. */
export const UNKNOWN_SOURCE = 'Other';

/** Groups by account, accounts and calendars alphabetical, the unnamed account last. */
export function groupCalendarsBySource(calendars: readonly AppleCalendar[]): CalendarGroup[] {
  const groups = new Map<string, AppleCalendar[]>();
  for (const calendar of calendars) {
    const source = calendar.sourceTitle.trim() || UNKNOWN_SOURCE;
    const list = groups.get(source) ?? [];
    list.push(calendar);
    groups.set(source, list);
  }
  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base' });
  return [...groups.entries()]
    .sort(([a], [b]) => (a === UNKNOWN_SOURCE ? 1 : b === UNKNOWN_SOURCE ? -1 : byName(a, b)))
    .map(([source, list]) => ({ source, calendars: [...list].sort((a, b) => byName(a.title, b.title)) }));
}

/**
 * What the native background task needs to apply the same filter without the webview: the ids
 * that are off, and the ids that are on although their kind is off by default. The task resolves
 * any other calendar (one added since) by its kind.
 */
export function nativeCalendarSelection(calendars: readonly AppleCalendar[]): {
  excludedCalendarIds: string[];
  includedCalendarIds: string[];
} {
  return {
    excludedCalendarIds: calendars.filter((c) => !c.included).map((c) => c.id).sort(),
    includedCalendarIds: calendars.filter((c) => c.included && !defaultIncluded(c.kind)).map((c) => c.id).sort(),
  };
}
