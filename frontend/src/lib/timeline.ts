/**
 * The Home timeline (design handoff §2): today's upcoming calendar events, the
 * now line, then recorded sessions grouped by day, with month headers (which
 * fold) for anything older than this week. Pure, so it can be reasoned about and
 * checked without React.
 */
import { format, isSameDay, startOfDay, subDays } from 'date-fns';

export type SessionStatus = 'sent' | 'imported' | 'partial' | 'writing' | 'new';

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
}

/** A calendar event later today. */
export interface UpcomingEvent {
  key: string;
  title: string;
  start: Date;
  location?: string | null;
  /** Suggested from the title / attendees (see `suggestTag`); never applied on its own. */
  tag?: string | null;
}

export type TimelineItem =
  | { kind: 'day'; key: string; label: string }
  | { kind: 'now'; key: string; label: string }
  | { kind: 'month'; key: string; monthKey: string; label: string; count: number; folded: boolean }
  | { kind: 'upcoming'; key: string; event: UpcomingEvent; meta: string }
  | { kind: 'session'; key: string; session: TimelineSession; meta: string };

export const STATUS_LABEL: Record<SessionStatus, string> = {
  sent: 'Sent',
  imported: 'Imported',
  partial: 'Partial',
  writing: 'Writing…',
  new: 'New',
};

/** A session that ended this recently is headed "Just now" instead of its day. */
const JUST_NOW_MS = 15 * 60 * 1000;

export interface BuildTimelineInput {
  sessions: TimelineSession[];
  upcoming: UpcomingEvent[];
  now: Date;
  /** null = "All". */
  tagFilter: string | null;
  /** "yyyy-MM" keys. */
  foldedMonths: string[];
}

const sameTag = (a?: string | null, b?: string | null) =>
  !!a && !!b && a.localeCompare(b, undefined, { sensitivity: 'accent' }) === 0;

const pad2 = (n: number) => String(n).padStart(2, '0');

/** "in 38 min", "in 1 h 38", "in 2 h". */
export function formatStartsIn(start: Date, now: Date): string {
  const minutes = Math.max(0, Math.ceil((start.getTime() - now.getTime()) / 60000));
  if (minutes < 60) return `in ${minutes} min`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return m === 0 ? `in ${h} h` : `in ${h} h ${pad2(m)}`;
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

/** `16:30 · Room 2 · in 1 h 38 · Bergman`. */
export function upcomingMeta(e: UpcomingEvent, now: Date): string {
  const parts = [format(e.start, 'HH:mm')];
  if (e.location) parts.push(e.location);
  parts.push(formatStartsIn(e.start, now));
  if (e.tag) parts.push(e.tag);
  return parts.join(' · ');
}

/** The first existing tag named in the event title or an attendee's name. */
export function suggestTag(title: string, attendees: string[], tags: string[]): string | null {
  const haystacks = [title, ...attendees];
  for (const tag of tags) {
    const escaped = tag.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    const re = new RegExp(`(^|[^\\p{L}\\p{N}])${escaped}($|[^\\p{L}\\p{N}])`, 'iu');
    if (haystacks.some((h) => re.test(h))) return tag;
  }
  return null;
}

export const monthKeyOf = (d: Date) => format(d, 'yyyy-MM');

function dayLabel(d: Date, now: Date): string {
  if (isSameDay(d, now)) return 'Today';
  if (isSameDay(d, subDays(now, 1))) return 'Yesterday';
  return d.getFullYear() === now.getFullYear() ? format(d, 'd MMMM') : format(d, 'd MMMM yyyy');
}

function monthLabel(d: Date, now: Date): string {
  return d.getFullYear() === now.getFullYear() ? format(d, 'MMMM') : format(d, 'MMMM yyyy');
}

function endedAt(s: TimelineSession): Date | null {
  if (s.endedAt) return new Date(s.endedAt);
  if (s.duration) return new Date(new Date(s.startedAt).getTime() + s.duration * 1000);
  return null;
}

export function buildTimeline({
  sessions,
  upcoming,
  now,
  tagFilter,
  foldedMonths,
}: BuildTimelineInput): TimelineItem[] {
  const visible = (tag?: string | null) => tagFilter === null || sameTag(tag, tagFilter);
  const items: TimelineItem[] = [];

  const upcomingToday = upcoming
    .filter((e) => e.start > now && isSameDay(e.start, now) && visible(e.tag))
    .sort((a, b) => a.start.getTime() - b.start.getTime());

  let lastDay = '';
  if (upcomingToday.length) {
    items.push({ kind: 'day', key: 'day-upcoming', label: 'Today' });
    for (const event of upcomingToday) {
      items.push({ kind: 'upcoming', key: `up-${event.key}`, event, meta: upcomingMeta(event, now) });
    }
    lastDay = 'Today';
  }
  items.push({ kind: 'now', key: 'now', label: `Now · ${format(now, 'HH:mm')}` });

  const weekStart = subDays(startOfDay(now), 6);
  const shown = sessions.filter((s) => visible(s.tag));
  const monthCounts = new Map<string, number>();
  for (const s of shown) {
    const d = new Date(s.startedAt);
    if (d < weekStart) monthCounts.set(monthKeyOf(d), (monthCounts.get(monthKeyOf(d)) ?? 0) + 1);
  }

  let lastMonth = '';
  for (const s of shown) {
    const start = new Date(s.startedAt);
    if (start < weekStart) {
      const mk = monthKeyOf(start);
      if (mk !== lastMonth) {
        items.push({
          kind: 'month',
          key: `month-${mk}`,
          monthKey: mk,
          label: monthLabel(start, now),
          count: monthCounts.get(mk) ?? 0,
          folded: foldedMonths.includes(mk),
        });
        lastMonth = mk;
        lastDay = '';
      }
      if (foldedMonths.includes(mk)) continue;
    }

    const ended = endedAt(s);
    const justNow = !!ended && now.getTime() - ended.getTime() < JUST_NOW_MS && now >= ended;
    const day = justNow ? 'Just now' : dayLabel(start, now);
    if (day !== lastDay) {
      items.push({ kind: 'day', key: `day-${s.id}`, label: day });
      lastDay = day;
    }
    items.push({ kind: 'session', key: `s-${s.id}`, session: s, meta: sessionMeta(s) });
  }
  return items;
}

/** Only the list's last row draws a bottom border; every row draws its top one. */
export function isLastRow(items: TimelineItem[], key: string): boolean {
  const rows = items.filter((i) => i.kind === 'session' || i.kind === 'upcoming');
  return rows.length > 0 && rows[rows.length - 1].key === key;
}

export function monthCountLabel(count: number, folded: boolean): string {
  return `${count} ${count === 1 ? 'session' : 'sessions'}${folded ? ' · folded' : ''}`;
}
