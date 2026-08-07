/**
 * Microsoft Calendar Service
 *
 * Handles all Microsoft Outlook/365 Calendar integration Tauri backend calls
 * (OAuth connect/disconnect, connection status). Mirrors calendarService.ts
 * exactly -- pure 1-to-1 wrapper, no error handling changes.
 */

import { invoke } from '@tauri-apps/api/core';
import { CalendarConnectionStatus, UpcomingCalendarEvent } from './calendarService';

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
    return invoke<string>('api_connect_microsoft_calendar');
  }

  async disconnect(): Promise<void> {
    return invoke<void>('api_disconnect_microsoft_calendar');
  }
}

// Export singleton instance
export const microsoftCalendarService = new MicrosoftCalendarService();
