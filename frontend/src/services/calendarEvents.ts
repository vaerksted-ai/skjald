import { appleCalendarService } from './appleCalendarService';
import { calendarService, type UpcomingCalendarEvent } from './calendarService';
import { microsoftCalendarService } from './microsoftCalendarService';

/**
 * Upcoming events from every source the person has connected (Apple Calendar on the device,
 * Google, Outlook), soonest first. A source that fails or is not connected adds nothing.
 */
export async function fetchUpcomingEvents(limit: number): Promise<UpcomingCalendarEvent[]> {
  const settled = await Promise.allSettled([
    appleCalendarService.getUpcomingEvents(limit),
    calendarService.getUpcomingEvents(limit),
    microsoftCalendarService.getUpcomingEvents(limit),
  ]);
  return settled
    .flatMap((r) => (r.status === 'fulfilled' && Array.isArray(r.value) ? r.value : []))
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start));
}
