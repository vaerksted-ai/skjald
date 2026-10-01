/**
 * Microsoft Calendar Service
 *
 * Handles all Microsoft Outlook/365 Calendar integration Tauri backend calls
 * (OAuth connect/disconnect, connection status). Mirrors calendarService.ts
 * exactly -- pure 1-to-1 wrapper, no error handling changes.
 */

import { invoke } from '@tauri-apps/api/core';
import { CalendarConnectionStatus, UpcomingCalendarEvent } from './calendarService';

/** Tells the reminder scheduler (`lib/calendarReminders.ts`) the set of calendars changed. */
function notifyCalendarChanged(): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new Event('skjald:calendar-changed'));
}

export class MicrosoftCalendarService {
  async getStatus(): Promise<CalendarConnectionStatus | null> {
    return invoke<CalendarConnectionStatus | null>('api_get_microsoft_calendar_connection_status');
  }

  /** Next few events on the connected calendar, soonest first. Empty when not connected. */
  async getUpcomingEvents(limit?: number): Promise<UpcomingCalendarEvent[]> {
    return invoke<UpcomingCalendarEvent[]>('api_get_upcoming_microsoft_calendar_events', { limit });
  }

  /** Runs the full OAuth consent flow (opens the system browser) and returns the connected email. */
  async connect(): Promise<string> {
    const email = await invoke<string>('api_connect_microsoft_calendar');
    notifyCalendarChanged();
    return email;
  }

  async disconnect(): Promise<void> {
    await invoke<void>('api_disconnect_microsoft_calendar');
    notifyCalendarChanged();
  }
}

// Export singleton instance
export const microsoftCalendarService = new MicrosoftCalendarService();
