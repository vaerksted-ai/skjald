/**
 * iOS calendar meeting reminders.
 *
 * iOS has no background execution (see CLAUDE.md's iOS section) and the calendar OAuth
 * fetch is on-demand only (`calendarService`/`microsoftCalendarService`), so there is no way
 * to notice a meeting starting while the app is backgrounded or closed the way desktop's
 * `calendar_reminder` Rust poller does. Instead, every time the app is foregrounded, this
 * fetches the connected calendars' upcoming events and schedules OS-level local
 * notifications (`@tauri-apps/plugin-notification`'s `Schedule.at`) for each one - those
 * then fire independent of whether the app is still running, same as an alarm.
 *
 * Desktop's native Record/Ignore notification (`meeting_detector`/`calendar_reminder`, Rust)
 * has no iOS equivalent API, so this uses the plugin's own action-button support instead
 * (`registerActionTypes`/`onAction`) - confirmed backed by real `UNNotificationCategory`/
 * `UNNotificationAction` Swift code in `tauri-plugin-notification` v2.3.3, not a stub.
 */

import {
  registerActionTypes,
  onAction,
  sendNotification,
  pending,
  cancel,
  Schedule,
} from '@tauri-apps/plugin-notification';
import { calendarService, UpcomingCalendarEvent } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { notificationSettingsService } from '@/services/notificationSettingsService';

export const MEETING_REMINDER_ACTION_TYPE_ID = 'meeting-reminder';
export const MEETING_REMINDER_ACTION_RECORD = 'record';
export const MEETING_REMINDER_ACTION_IGNORE = 'ignore';

/** How many events (soonest first) to consider from each connected calendar. */
const FETCH_LIMIT = 20;

/**
 * The real shape of the `onAction` callback payload, per `tauri-plugin-notification`'s
 * iOS `NotificationHandler.swift`: `didReceive(response:)` extracts `actionIdentifier` and
 * emits `{ actionId, inputValue, notification }`. The vendored `.d.ts` types this callback
 * as `(notification: Options) => void`, which doesn't match what's actually sent - so this
 * is hand-declared from the native source rather than trusted from the package's types.
 */
export interface MeetingReminderActionEvent {
  actionId: string;
  inputValue?: string;
  notification?: { extra?: Record<string, unknown> };
}

/** Registers the Record/Ignore action buttons. Call once, on app startup. */
export async function registerMeetingReminderActionType(): Promise<void> {
  await registerActionTypes([
    {
      id: MEETING_REMINDER_ACTION_TYPE_ID,
      actions: [
        // `foreground: true` makes iOS open the app UI on tap rather than attempting a
        // background-only handler, which is unverified territory for this plugin version -
        // the user lands in-app and hits the same Record path as the IosRecordBar button.
        { id: MEETING_REMINDER_ACTION_RECORD, title: 'Record', foreground: true },
        { id: MEETING_REMINDER_ACTION_IGNORE, title: 'Ignore' },
      ],
    },
  ]);
}

/** Subscribes to action-button taps. Returns an unsubscribe function. */
export async function subscribeMeetingReminderActions(
  onAction_: (event: MeetingReminderActionEvent) => void
): Promise<() => void> {
  const listener = await onAction((event) => onAction_(event as unknown as MeetingReminderActionEvent));
  return () => {
    void listener.unregister();
  };
}

interface PendingEvent {
  summary: string;
  start: Date;
  meetingLink: string;
}

async function fetchPendingEvents(): Promise<PendingEvent[]> {
  const toPendingEvents = (events: UpcomingCalendarEvent[]): PendingEvent[] =>
    events
      .filter((event): event is UpcomingCalendarEvent & { meeting_link: string } => !!event.meeting_link)
      .map((event) => ({
        summary: event.summary,
        start: new Date(event.start),
        meetingLink: event.meeting_link,
      }));

  const [google, microsoft] = await Promise.all([
    calendarService.getUpcomingEvents(FETCH_LIMIT).catch(() => []),
    microsoftCalendarService.getUpcomingEvents(FETCH_LIMIT).catch(() => []),
  ]);

  return [...toPendingEvents(google), ...toPendingEvents(microsoft)];
}

/**
 * A deterministic 31-bit id from an (event start, lead time) pair - `sendNotification`
 * requires a 32-bit integer id, and the same pair must always produce the same id across
 * app opens so `pending()` can be used to dedupe instead of re-scheduling (or double
 * notifying for) the same reminder every time the app is foregrounded.
 */
function reminderId(startMs: number, minutesBefore: number): number {
  const key = `${Math.round(startMs / 1000)}:${minutesBefore}`;
  let hash = 0x811c9dc5;
  for (let i = 0; i < key.length; i++) {
    hash ^= key.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 1;
}

function meetingReminderBody(summary: string, minutesBefore: number): string {
  if (minutesBefore === 0) {
    return `${summary} is starting now`;
  }
  return `${summary} starts in ${minutesBefore} minute${minutesBefore === 1 ? '' : 's'}`;
}

/**
 * Fetches upcoming calendar events and (re)schedules local notifications for each one that
 * has a meeting link, at each configured lead time plus the meeting's start itself. Safe to
 * call repeatedly (e.g. on every foreground) - already-scheduled reminders are left alone,
 * and reminders for events that no longer appear (past, moved, deleted) are canceled.
 *
 * This app doesn't schedule any other kind of notification today, so every currently
 * `pending()` notification is assumed to belong to this scheduler - if that changes, this
 * dedupe/cancel logic will need to filter by id namespace instead.
 */
export async function scheduleCalendarReminders(): Promise<void> {
  const settings = await notificationSettingsService.getSettings().catch(() => null);
  if (!settings || !settings.notification_preferences.show_meeting_reminders) {
    const stale = await pending().catch(() => []);
    if (stale.length > 0) {
      await cancel(stale.map((n) => n.id)).catch(() => {});
    }
    return;
  }

  const leadMinutes = Array.from(
    new Set([...settings.notification_preferences.meeting_reminder_minutes, 0])
  );

  const events = await fetchPendingEvents();
  const now = Date.now();

  const desired = new Map<number, { title: string; body: string; fireAt: Date; meetingLink: string }>();
  for (const event of events) {
    for (const minutesBefore of leadMinutes) {
      const fireAt = new Date(event.start.getTime() - minutesBefore * 60_000);
      if (fireAt.getTime() <= now) {
        continue; // already past - nothing to schedule
      }
      desired.set(reminderId(event.start.getTime(), minutesBefore), {
        title: 'Meeting reminder',
        body: meetingReminderBody(event.summary, minutesBefore),
        fireAt,
        meetingLink: event.meetingLink,
      });
    }
  }

  const alreadyPending = await pending().catch(() => []);
  const alreadyPendingIds = new Set(alreadyPending.map((n) => n.id));

  const stalePendingIds = alreadyPending.filter((n) => !desired.has(n.id)).map((n) => n.id);
  if (stalePendingIds.length > 0) {
    await cancel(stalePendingIds).catch(() => {});
  }

  for (const [id, reminder] of desired) {
    if (alreadyPendingIds.has(id)) {
      continue;
    }
    sendNotification({
      id,
      title: reminder.title,
      body: reminder.body,
      schedule: Schedule.at(reminder.fireAt),
      actionTypeId: MEETING_REMINDER_ACTION_TYPE_ID,
      extra: { meetingLink: reminder.meetingLink },
    });
  }
}
