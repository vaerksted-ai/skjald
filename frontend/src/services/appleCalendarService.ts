/**
 * Apple Calendar through EventKit (iOS): the calendars already on the device, read-only, no sign-in.
 * See src-tauri/src/eventkit.rs. Off iOS `supported` is false and there are no events.
 */

import { invoke } from '@tauri-apps/api/core';
import type { UpcomingCalendarEvent } from './calendarService';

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

/**
 * What to tell the person when the calendars cannot be read: iOS decides, and only iOS Settings can
 * change it. `null` while there is nothing to say.
 */
export function appleCalendarProblem(status: AppleCalendarStatus | null | undefined): string | null {
  if (!status?.supported) return null;
  switch (status.state) {
    case 'denied':
      return 'Calendar access is off. Turn it on in Settings › Skjald › Calendars.';
    case 'restricted':
      return 'Calendar access is restricted on this iPhone.';
    case 'write_only':
      return 'Skjald can add events but not read them. Allow full access in Settings › Skjald › Calendars.';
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

  /** Next few events, soonest first. Empty when unsupported, switched off or not permitted. */
  getUpcomingEvents: (limit?: number): Promise<UpcomingCalendarEvent[]> =>
    invoke<UpcomingCalendarEvent[]>('eventkit_upcoming_events', { limit }).catch(() => []),
};
