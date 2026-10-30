/**
 * The Home list (design handoff v5, "Home"): today's upcoming calendar events, then
 * recorded sessions in groups. Today, Yesterday and Last week are always open; months
 * and "Earlier" are folded until the person opens them. Pure, so it can be reasoned
 * about and checked without React.
 */
import { format, isSameDay, startOfDay, subDays, addDays } from 'date-fns';
import type { EventSource } from './reminderRecordTarget';

export type SessionStatus = 'sent' | 'watch' | 'imported' | 'partial' | 'writing' | 'new';

/** A recorded session, as `api_get_timeline` returns it. */
export interface TimelineSession {
  id: string;
  title: string;
  startedAt: string;
  endedAt?: string | null;
  /** Seconds. */
  duration?: number | null;
  languages: string[];
  tag?: string | null;
  status?: SessionStatus | null;
  /**
   * Where the session came from ('watch' for one handed over by the Watch). The core's
   * timeline does not send this yet; Home shows the WATCH tag once it does.
   */
  source?: string | null;
}

/** A calendar event later today. */
export interface UpcomingEvent {
  key: string;
  title: string;
  start: Date;
  /** When it ends; an event still running stays in Today so Record can still be pressed for it. */
  end?: Date;
  /** The calendar event's id and source (what Record links the session to). */
  id?: string;
  source?: EventSource;
  /** The other attendees' names, to pre-fill the consent screen. */
  attendees?: string[];
}

/** A group of sessions. `count` is null for Today, which is not counted. */
export interface TimelineGroup {
  key: string;
  label: string;
  count: number | null;
  /** Months and "Earlier" fold; Today, Yesterday and Last week do not. */
  foldable: boolean;
  folded: boolean;
}

export type TimelineItem =
  | ({ kind: 'group' } & TimelineGroup)
  | { kind: 'upcoming'; key: string; event: UpcomingEvent; time: string; soon: boolean }
  | { kind: 'session'; key: string; session: TimelineSession; when: string; unfinished: boolean; fromWatch: boolean };

export const STATUS_LABEL: Record<SessionStatus, string> = {
  sent: 'Sent',
  watch: 'Watch',
  imported: 'Imported',
  partial: 'Partial',
  writing: 'Writing…',
  new: 'New',
};

/** Started, not over, and not an all-day entry. */
function isRunning(e: UpcomingEvent, now: Date): boolean {
  if (!e.end) return false;
  const length = e.end.getTime() - e.start.getTime();
  return e.start <= now && e.end > now && length < 20 * 60 * 60 * 1000;
}

/** An upcoming row gets the Record pill when the event starts within this. */
export const SOON_MS = 15 * 60 * 1000;

/** How many meetings from later days "Coming up" lists. */
export const COMING_UP_LIMIT = 4;

/** How many month groups sit below Last week before the rest is "Earlier". */
const MONTH_GROUPS = 3;

export interface BuildTimelineInput {
  sessions: TimelineSession[];
  upcoming: UpcomingEvent[];
  now: Date;
  /** Keys of the foldable groups the person has opened (a month's "yyyy-MM", or "earlier"). */
  unfolded: string[];
}

/** "48 min"; a session under a minute still reads "1 min". */
export function formatDurationMinutes(seconds: number): string {
  return `${Math.max(1, Math.round(seconds / 60))} min`;
}

/** `14:02 · 48 min · DA, EN · Roadmap · Sent` (rendered uppercase by the row's style). */
export function sessionMeta(s: TimelineSession): string {
  const parts = [format(new Date(s.startedAt), 'HH:mm')];
  if (s.duration && s.duration > 0) parts.push(formatDurationMinutes(s.duration));
  if (s.languages.length) parts.push(s.languages.map((l) => l.toUpperCase()).join(', '));
  if (s.tag) parts.push(s.tag);
  if (s.status) parts.push(STATUS_LABEL[s.status]);
  return parts.join(' · ');
}

export const monthKeyOf = (d: Date) => format(d, 'yyyy-MM');

function monthLabel(d: Date, now: Date): string {
  return d.getFullYear() === now.getFullYear() ? format(d, 'MMMM') : format(d, 'MMMM yyyy');
}

/**
 * The row's right-aligned date, one format for past and upcoming rows: the time today, "Tue 09:30"
 * within a week either side, else "9 Jul" ("9 Jul 10:00" ahead, where the time matters). It is
 * the same string a past row and a "Coming up" row show, so the two read alike.
 */
export function rowWhen(start: Date, now: Date): string {
  const today = startOfDay(now);
  if (start >= today && start < addDays(today, 1)) return format(start, 'HH:mm');
  if (start >= subDays(today, 7) && start < addDays(today, 7)) return format(start, 'EEE HH:mm');
  const day = start.getFullYear() === now.getFullYear() ? format(start, 'd MMM') : format(start, 'd MMM yyyy');
  return start > now ? `${day} ${format(start, 'HH:mm')}` : day;
}

/** `sessions` newest first, as `api_get_timeline` returns them. */
export function buildTimeline({ sessions, upcoming, now, unfolded }: BuildTimelineInput): TimelineItem[] {
  const today = startOfDay(now);
  const yesterday = subDays(today, 1);
  const weekStart = subDays(today, 7);

  const buckets = new Map<string, TimelineSession[]>();
  const monthOrder: string[] = [];
  const monthLabels = new Map<string, string>();
  for (const s of sessions) {
    const start = new Date(s.startedAt);
    let key: string;
    if (start >= today) key = 'today';
    else if (start >= yesterday) key = 'yesterday';
    else if (start >= weekStart) key = 'lastweek';
    else {
      const mk = monthKeyOf(start);
      if (!monthLabels.has(mk)) {
        monthLabels.set(mk, monthLabel(start, now));
        monthOrder.push(mk);
      }
      key = monthOrder.indexOf(mk) < MONTH_GROUPS ? mk : 'earlier';
    }
    buckets.set(key, [...(buckets.get(key) ?? []), s]);
  }

  const upcomingToday = upcoming
    .filter((e) => isSameDay(e.start, now) && (e.start > now || isRunning(e, now)))
    .sort((a, b) => a.start.getTime() - b.start.getTime());

  // Meetings on later days, so Home is not blank on an evening with nothing left today. The next few
  // only, under their own heading right after Today.
  const comingUp = upcoming
    .filter((e) => e.start >= addDays(today, 1))
    .sort((a, b) => a.start.getTime() - b.start.getTime())
    .slice(0, COMING_UP_LIMIT);

  const layout: { key: string; label: string; foldable: boolean }[] = [
    { key: 'today', label: 'Today', foldable: false },
    { key: 'yesterday', label: 'Yesterday', foldable: false },
    { key: 'lastweek', label: 'Last week', foldable: false },
    ...monthOrder.slice(0, MONTH_GROUPS).map((mk) => ({ key: mk, label: monthLabels.get(mk)!, foldable: true })),
    { key: 'earlier', label: 'Earlier', foldable: true },
  ];

  const items: TimelineItem[] = [];
  const pushComingUp = () => {
    if (!comingUp.length) return;
    items.push({ kind: 'group', key: 'comingup', label: 'Coming up', count: null, foldable: false, folded: false });
    for (const event of comingUp) {
      items.push({
        kind: 'upcoming',
        key: `up-${event.key}`,
        event,
        time: rowWhen(event.start, now),
        soon: false,
      });
    }
  };
  for (const { key, label, foldable } of layout) {
    const list = buckets.get(key) ?? [];
    const isToday = key === 'today';
    // Today is also where the upcoming events live; the rest are omitted when empty.
    if (!list.length && !(isToday && upcomingToday.length)) {
      if (isToday) pushComingUp();
      continue;
    }
    const folded = foldable && !unfolded.includes(key);
    items.push({ kind: 'group', key, label, count: isToday ? null : list.length, foldable, folded });
    if (isToday) {
      for (const event of upcomingToday) {
        items.push({
          kind: 'upcoming',
          key: `up-${event.key}`,
          event,
          time: format(event.start, 'HH:mm'),
          soon: event.start.getTime() - now.getTime() <= SOON_MS,
        });
      }
    }
    if (folded) continue;
    for (const s of list) {
      items.push({
        kind: 'session',
        key: `s-${s.id}`,
        session: s,
        when: rowWhen(new Date(s.startedAt), now),
        unfinished: s.status === 'partial',
        fromWatch: s.status === 'watch',
      });
    }
    if (isToday) pushComingUp();
  }
  return items;
}
