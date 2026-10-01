import { appleCalendarService } from './appleCalendarService';
import { calendarService, type UpcomingCalendarEvent } from './calendarService';
import { microsoftCalendarService } from './microsoftCalendarService';

/** The same meeting seen through two sources: same title, starting the same minute. */
function sameMeeting(event: UpcomingCalendarEvent): string {
  const start = Math.floor(Date.parse(event.start) / 60_000);
  return `${event.summary.trim().toLowerCase().replace(/\s+/g, ' ')}|${Number.isFinite(start) ? start : event.start}`;
}

/**
 * One entry per meeting. Apple Calendar often shows the same Google or Outlook events that Skjald's own
 * connections return, so without this Home, the reminders and the watch would list it twice and
 * fire two reminders. The earliest source in `events` wins (callers pass Apple first); what it
 * lacks (a link, a place, attendees) is filled in from the copies.
 */
export function mergeDuplicateEvents(events: readonly UpcomingCalendarEvent[]): UpcomingCalendarEvent[] {
  const byMeeting = new Map<string, UpcomingCalendarEvent>();
  for (const event of events) {
    const key = sameMeeting(event);
    const kept = byMeeting.get(key);
    if (!kept) {
      byMeeting.set(key, {
        ...event,
        attendees: [...event.attendees],
        ...(event.sources ? { sources: [...event.sources] } : {}),
        ...(event.alsoIds ? { alsoIds: [...event.alsoIds] } : {}),
      });
      continue;
    }
    // The winner keeps its own id and source; the others' ids are kept beside it, so a later
    // write-back can still find the meeting on the calendar that lost.
    for (const other of [event.id, ...(event.alsoIds ?? [])]) {
      if (other && other !== kept.id && !kept.alsoIds?.includes(other)) kept.alsoIds = [...(kept.alsoIds ?? []), other];
    }
    // Remember every source that listed it: the reminder store needs to know a meeting is also
    // on Google/Outlook (calendarReminders.ts, `buildReminderStorePayload`).
    for (const source of event.sources ?? []) {
      if (!kept.sources?.includes(source)) kept.sources = [...(kept.sources ?? []), source];
    }
    kept.calendar_link ??= event.calendar_link;
    kept.meeting_link ??= event.meeting_link;
    kept.location ??= event.location;
    const known = new Set(kept.attendees.map((name) => name.toLowerCase()));
    for (const name of event.attendees) {
      if (!known.has(name.toLowerCase())) {
        known.add(name.toLowerCase());
        kept.attendees.push(name);
      }
    }
  }
  return [...byMeeting.values()];
}

/**
 * Upcoming events from every source the person has connected (Apple Calendar on the device,
 * Google, Outlook), soonest first, each meeting once. A source that fails or is not connected adds
 * nothing.
 */
export async function fetchUpcomingEvents(limit: number): Promise<UpcomingCalendarEvent[]> {
  // Apple first: it wins a duplicate.
  const settled = await Promise.allSettled([
    appleCalendarService.getUpcomingEvents(limit),
    calendarService.getUpcomingEvents(limit),
    microsoftCalendarService.getUpcomingEvents(limit),
  ]);
  const sources = ['apple', 'google', 'microsoft'] as const;
  const all = settled.flatMap((r, i) =>
    r.status === 'fulfilled' && Array.isArray(r.value)
      ? r.value.map((e) => ({ ...e, source: sources[i], sources: [sources[i]] }))
      : []
  );
  return mergeDuplicateEvents(all).sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
}
