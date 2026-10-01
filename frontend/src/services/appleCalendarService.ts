/**
 * Apple Calendar through EventKit (iOS and macOS): the calendars already on the device, read-only, no sign-in.
 * See src-tauri/src/eventkit.rs. Elsewhere `supported` is false and there are no events.
 */

import { invoke } from '@tauri-apps/api/core';
import type { UpcomingCalendarEvent } from './calendarService';
import type { AppleCalendar } from '@/lib/appleCalendars';

export type AppleCalendarState = 'not_determined' | 'authorized' | 'write_only' | 'denied' | 'restricted';

export interface AppleCalendarStatus {
  supported: boolean;
  state?: AppleCalendarState;
  /** Whether Skjald uses the device's calendars (a preference; the permission itself is iOS's). */
  enabled?: boolean;
}

export const NO_APPLE_CALENDAR: AppleCalendarStatus = { supported: false };

/** Skjald may read the calendars: permitted by iOS and not switched off here. */
export function appleCalendarConnected(status: AppleCalendarStatus | null | undefined): boolean {
  return !!status && status.supported && status.state === 'authorized' && status.enabled !== false;
}

/** Where the person turns the permission back on. */
export function appleCalendarSettingsPath(isMac: boolean): string {
  return isMac ? 'System Settings › Privacy & Security › Calendars' : 'Settings › Skjald › Calendars';
}

/**
 * What to tell the person when the calendars cannot be read: the system decides, and only its
 * settings can change it. `device` is the word from `deviceWordNow()` ("phone", "iPad", "Mac").
 * `null` while there is nothing to say.
 */
export function appleCalendarProblem(
  status: AppleCalendarStatus | null | undefined,
  device: string = 'phone',
): string | null {
  if (!status?.supported) return null;
  const where = appleCalendarSettingsPath(device === 'Mac');
  switch (status.state) {
    case 'denied':
      return `Calendar access is off. Turn it on in ${where}.`;
    case 'restricted':
      return `Calendar access is restricted on this ${device}.`;
    case 'write_only':
      return `Skjald can add events but not read them. Allow full access in ${where}.`;
    default:
      return null;
  }
}

/** Tells the reminder scheduler (`lib/calendarReminders.ts`) the set of calendars changed. */
function notifyCalendarChanged(): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new Event('skjald:calendar-changed'));
}

export const appleCalendarService = {
  status: (): Promise<AppleCalendarStatus> =>
    invoke<AppleCalendarStatus>('eventkit_status').catch(() => NO_APPLE_CALENDAR),

  /** Asks iOS for access if it has not been asked, and turns the use on. */
  async connect(): Promise<AppleCalendarStatus> {
    const status = await invoke<AppleCalendarStatus>('eventkit_connect');
    notifyCalendarChanged();
    return status;
  },

  /** Stops using the device's calendars. The permission stays in iOS Settings. */
  async disconnect(): Promise<void> {
    await invoke<void>('eventkit_disconnect');
    notifyCalendarChanged();
  },

  /** Every calendar on the device with whether it counts. Empty when unsupported or not permitted. */
  calendars: (): Promise<AppleCalendar[]> => invoke<AppleCalendar[]>('eventkit_calendars').catch(() => []),

  /** The person's explicit choice for one calendar; it always wins over the kind's default. */
  async setCalendarIncluded(id: string, included: boolean): Promise<void> {
    await invoke<void>('eventkit_set_calendar_included', { id, included });
    notifyCalendarChanged();
  },

  /** Next few events, soonest first. Empty when unsupported, switched off or not permitted. */
  getUpcomingEvents: (limit?: number): Promise<UpcomingCalendarEvent[]> =>
    invoke<UpcomingCalendarEvent[]>('eventkit_upcoming_events', { limit }).catch(() => []),
};
