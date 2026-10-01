/**
 * Calendar Service
 *
 * Handles all Google Calendar integration Tauri backend calls (OAuth
 * connect/disconnect, connection status).
 * Pure 1-to-1 wrapper - no error handling changes, exact same behavior as direct invoke calls.
 */

import { invoke } from '@tauri-apps/api/core';
import type { EventSource } from '@/lib/reminderRecordTarget';

export interface CalendarConnectionStatus {
  email: string;
  connected_at: string;
}

export interface UpcomingCalendarEvent {
  /**
   * The provider's event id (EventKit's `eventIdentifier`, Google's or Graph's event id). With
   * `source`, a stable identity for the event; Record on a reminder links the session to it.
   * Absent only for events from a build that predates it.
   */
  id?: string;
  /** Which calendar produced the event (the winner, when sources are merged). */
  source?: EventSource;
  /** The same meeting's ids from the other calendars it was merged with (`calendarEvents.ts`). */
  alsoIds?: string[];
  summary: string;
  start: string;
  end: string;
  calendar_link: string | null;
  meeting_link: string | null;
  location: string | null;
  /** Other attendees' names (the user excluded). */
  attendees: string[];
  /** Set when sources are merged (`calendarEvents.ts`); the reminder scheduler uses it. */
  sources?: EventSource[];
}

/** Tells the reminder scheduler (`lib/calendarReminders.ts`) the set of calendars changed. */
function notifyCalendarChanged(): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new Event('skjald:calendar-changed'));
}

export class CalendarService {
  async getStatus(): Promise<CalendarConnectionStatus | null> {
    return invoke<CalendarConnectionStatus | null>('api_get_calendar_connection_status');
  }

  /** Next few events on the connected calendar, soonest first. Empty when not connected. */
  async getUpcomingEvents(limit?: number): Promise<UpcomingCalendarEvent[]> {
    return invoke<UpcomingCalendarEvent[]>('api_get_upcoming_calendar_events', { limit });
  }

  /** Runs the full OAuth consent flow (opens the system browser) and returns the connected email. */
  async connect(): Promise<string> {
    const email = await invoke<string>('api_connect_google_calendar');
    notifyCalendarChanged();
    return email;
  }

  async disconnect(): Promise<void> {
    await invoke<void>('api_disconnect_google_calendar');
    notifyCalendarChanged();
  }
}

// Export singleton instance
export const calendarService = new CalendarService();
