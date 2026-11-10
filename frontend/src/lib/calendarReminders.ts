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
 *
 * Two action *categories* are registered rather than one, matching the two lock-screen
 * prompt variants from the design: a calendar event carrying a video link (both Record / Not now). `UNNotificationCategory` action titles are fixed per category, so distinct button
 * copy requires distinct category ids - the two share the same `record`/`dismiss` action ids
 * so `IosShell`'s tap handler doesn't need to know which category fired.
 */

import {
  registerActionTypes,
  onAction,
  sendNotification,
  pending,
  cancel,
  Schedule,
} from '@tauri-apps/plugin-notification';
import type { UpcomingCalendarEvent } from '@/services/calendarService';
import { fetchUpcomingEvents } from '@/services/calendarEvents';
import { notificationSettingsService } from '@/services/notificationSettingsService';
import { callAudioService } from '@/services/callAudioService';
import { webhookService } from '@/services/webhookService';
import { invoke } from '@tauri-apps/api/core';
import { appleCalendarConnected, appleCalendarService } from '@/services/appleCalendarService';
import { nativeCalendarSelection, type AppleCalendar } from '@/lib/appleCalendars';
import { reminderLeadMinutes } from '@/lib/notificationPrefs';
import { buildReminderExtra, type EventSource } from '@/lib/reminderRecordTarget';
import {
  OUTCOME_READY_ACTION_TYPES,
  outcomeReadySendActionTypes,
  type OutcomeDestination,
} from '@/lib/outcomeReadyNotifications';

/** Category for events with a joinable video link. */
export const MEETING_REMINDER_ACTION_TYPE_CALL_ID = 'meeting-reminder-call';
/** Category for events with no link on the invite - "record the room" instead. */
export const MEETING_REMINDER_ACTION_TYPE_ROOM_ID = 'meeting-reminder-room';
export const MEETING_REMINDER_ACTION_RECORD = 'record';
export const MEETING_REMINDER_ACTION_DISMISS = 'dismiss';

/** How many events (soonest first) to consider from each connected calendar. */
const FETCH_LIMIT = 20;

/**
 * Skip firing a reminder whose target time is this close to (or past) "now", rather than
 * only filtering out exact past times. `sendNotification` -> `new window.Notification(...)`
 * -> `plugin:notification|notify` involves a few async hops (see below), so a fire time
 * computed as barely-in-the-future can still lose the race and reach the native side after
 * it's technically passed, which iOS rejects with `NotificationError.pastScheduledTime`.
 */
const PAST_TIME_BUFFER_MS = 10_000;

let unhandledRejectionListenerInstalled = false;

/**
 * `sendNotification` (`@tauri-apps/plugin-notification`) is typed as returning `void`, not a
 * `Promise` - misleadingly, since its real implementation (`window.Notification`, injected by
 * the plugin's `init-iife.js`) fires off an async IPC call to the native `notify` command and
 * never exposes or awaits the resulting promise. Any native-side rejection - e.g. iOS's
 * `NotificationError.pastScheduledTime` - therefore becomes an *unhandled promise rejection*
 * with no way for calling code to `try/catch` it directly. This is the only way to observe
 * those failures: a global listener, installed once.
 */
function installUnhandledRejectionLogger(): void {
  if (unhandledRejectionListenerInstalled || typeof window === 'undefined') {
    return;
  }
  unhandledRejectionListenerInstalled = true;
  window.addEventListener('unhandledrejection', (event) => {
    console.error('[calendarReminders] unhandled promise rejection (likely a native notification error):', event.reason);
  });
}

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

/**
 * Registers every lock-screen action-button category the app uses. Call once, on app
 * startup. iOS keeps only the categories from the latest registration
 * (`setNotificationCategories` replaces the set), so the outcome-ready categories are
 * registered here too rather than in a second call that would wipe these.
 */
export async function registerMeetingReminderActionType(): Promise<void> {
  installRescheduleTriggers();
  // The outcome notification's "Send to <Destination>" button is one category per enabled
  // destination; no destinations (or a read failure) leaves the Open-only category.
  const destinations = await webhookService
    .listWebhooks()
    .then((list) => list as unknown as OutcomeDestination[])
    .catch(() => [] as OutcomeDestination[]);
  // `foreground: true` on the record action makes iOS open the app UI on tap rather than
  // attempting a background-only handler, which is unverified territory for this plugin
  // version - the user lands in-app and hits the same Record path as the IosRecordBar button.
  await registerActionTypes([
    {
      id: MEETING_REMINDER_ACTION_TYPE_CALL_ID,
      actions: [
        { id: MEETING_REMINDER_ACTION_RECORD, title: 'Record', foreground: true },
        { id: MEETING_REMINDER_ACTION_DISMISS, title: 'Not now' },
      ],
    },
    {
      id: MEETING_REMINDER_ACTION_TYPE_ROOM_ID,
      actions: [
        { id: MEETING_REMINDER_ACTION_RECORD, title: 'Record', foreground: true },
        { id: MEETING_REMINDER_ACTION_DISMISS, title: 'Not now' },
      ],
    },
    ...OUTCOME_READY_ACTION_TYPES,
    ...outcomeReadySendActionTypes(destinations),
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

export interface PendingEvent {
  summary: string;
  start: Date;
  /** `null` for events with no video link on the invite - the "record the room" case. */
  meetingLink: string | null;
  /** Which connected calendar the event came from; the native background refresh needs to know. */
  sources?: EventSource[];
  /** The event's id and the calendar that id belongs to (the merge winner's); what Record links to. */
  id?: string;
  source?: EventSource;
  /** The other attendees' names; the notification carries a capped copy for the consent screen. */
  attendees?: string[];
}

/** Apple Calendar is read natively too; Google and Outlook only through the Rust core. */
export type { EventSource };

/**
 * Works around a real bug in `tauri-plugin-notification` v2.3.3's iOS `Schedule.at` handling
 * (`Notification.swift`'s `handleScheduledNotification`): the `DateFormatter` it uses to parse
 * the scheduled date string sets `dateFormat = "yyyy-MM-dd'T'HH:mm:ss.SSS'Z'"` with the `'Z'`
 * quoted (a literal character to match, not a timezone marker) and never sets `.timeZone`, so
 * it defaults to the device's *local* timezone. `Schedule.at(date)` serializes via
 * `date.toISOString()` (always UTC), so on any device not in UTC+0 - e.g. Nutty, in CEST
 * (UTC+2) - the UTC digits get reinterpreted as local time, silently shifting the "real" fire
 * instant backwards by the UTC offset (2 hours in CEST), which is why every scheduled
 * reminder came back `NotificationError.pastScheduledTime` even with minutes of true margin.
 *
 * The fix here: hand the buggy formatter a `Date` whose UTC-serialized digits are the
 * *target's local wall-clock* digits, so that when it wrongly reinterprets those digits as
 * local time, it reconstructs the correct absolute instant. Safe to remove once upstream sets
 * `dateFormatter.timeZone = TimeZone(identifier: "UTC")` (or the app updates past whichever
 * plugin version fixes it) - this exists purely to route around that native bug.
 */
function toBuggyIosScheduleDate(date: Date): Date {
  return new Date(
    Date.UTC(
      date.getFullYear(),
      date.getMonth(),
      date.getDate(),
      date.getHours(),
      date.getMinutes(),
      date.getSeconds(),
      date.getMilliseconds()
    )
  );
}

async function fetchPendingEvents(): Promise<PendingEvent[]> {
  const toPendingEvents = (events: UpcomingCalendarEvent[]): PendingEvent[] =>
    events.map((event) => ({
      summary: event.summary,
      start: new Date(event.start),
      meetingLink: event.meeting_link,
      sources: event.sources,
      id: event.id,
      source: event.source,
      attendees: event.attendees,
    }));

  return toPendingEvents(await fetchUpcomingEvents(FETCH_LIMIT));
}

/** Mirrors the Rust side's `infer_platform` (`calendar_reminder/poller.rs`) - human label. */
function inferMeetingPlatformLabel(meetingLink: string): string {
  if (meetingLink.includes('zoom.us')) {
    return 'Zoom';
  }
  if (meetingLink.includes('meet.google.com')) {
    return 'Google Meet';
  }
  if (meetingLink.includes('teams.microsoft.com') || meetingLink.includes('teams.live.com')) {
    return 'Microsoft Teams';
  }
  return 'Video call';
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

/** The two bodies. The call one has a `{platform}` slot; the native refresh fills it the same way. */
export const REMINDER_BODY_CALL = '{platform} call. Skjald records the room, not the call audio.';
/** The same prompt in a build that can capture call audio (iOS with the broadcast extension). */
export const REMINDER_BODY_CALL_WITH_AUDIO =
  '{platform} call. Skjald records the room; tap Capture call audio while recording to add the call.';
export const REMINDER_BODY_ROOM = 'No link on the invite, so record the room from here.';

export interface MeetingReminderContent {
  title: string;
  body: string;
  actionTypeId: string;
}

/**
 * "Standup starts in 5 minutes", or "Standup starts now" at the start itself (prototype
 * `notifs`). One title for both variants; only the body differs.
 */
export function meetingReminderTitle(summary: string, minutesBefore: number): string {
  if (minutesBefore === 0) return `${summary} starts now`;
  return `${summary} starts in ${minutesBefore} minute${minutesBefore === 1 ? '' : 's'}`;
}

/**
 * The two lock-screen prompt variants: an event with a video link, and one with no link at all
 * ("No link on the invite, so record the room from here."). Both offer Record / Not now. iPhone
 * hears the room, not the call (README section 5), so the linked variant says so instead of
 * promising the call; in a build with call-audio capture it says how to add the call. Reminders fire on calendar time alone - there's no window-detection
 * signal on iOS the way `meeting_detector` has on desktop.
 */
export function meetingReminderContent(
  summary: string,
  minutesBefore: number,
  meetingLink: string | null,
  /** This build can capture the other side of a call (docs/IOS_SYSTEM_AUDIO.md). */
  callAudio = false
): MeetingReminderContent {
  const title = meetingReminderTitle(summary, minutesBefore);
  if (meetingLink) {
    const platform = inferMeetingPlatformLabel(meetingLink);
    return {
      title,
      body: (callAudio ? REMINDER_BODY_CALL_WITH_AUDIO : REMINDER_BODY_CALL).replace('{platform}', platform),
      actionTypeId: MEETING_REMINDER_ACTION_TYPE_CALL_ID,
    };
  }

  return {
    title,
    body: REMINDER_BODY_ROOM,
    actionTypeId: MEETING_REMINDER_ACTION_TYPE_ROOM_ID,
  };
}

/** How far ahead reminders are scheduled. Events beyond it are picked up on a later refresh. */
export const SCHEDULE_HORIZON_MS = 48 * 60 * 60_000;

/**
 * iOS keeps at most 64 pending local notifications per app, dropping the rest without a
 * word, so stay under it and keep the soonest ones.
 */
export const MAX_SCHEDULED_REMINDERS = 60;

export interface PlannedReminder extends MeetingReminderContent {
  id: number;
  fireAt: Date;
  meetingLink: string | null;
  /** Every source that produced this reminder (one meeting on two calendars has two). */
  sources: EventSource[];
  /**
   * The notification's extra data (all strings): `meetingLink`, and what Record needs to know
   * which meeting it is for (`eventId`, `source`, `title`, `start`, `attendees`). See
   * `reminderRecordTarget.ts`; `ReminderPlanner.swift` builds the same keys.
   */
  extra: Record<string, string>;
}

/**
 * The reminders that should be pending: one per event at the chosen lead time, for events
 * starting within the horizon, soonest first, capped. Pure: no plugin, no clock.
 */
export function planReminders(
  events: readonly PendingEvent[],
  leadMinutes: number,
  now: number,
  horizonMs: number = SCHEDULE_HORIZON_MS,
  cap: number = MAX_SCHEDULED_REMINDERS,
  callAudio = false,
): PlannedReminder[] {
  const planned: PlannedReminder[] = [];
  const seen = new Map<number, PlannedReminder>();
  for (const event of events) {
    const startMs = event.start.getTime();
    const fireAt = new Date(startMs - leadMinutes * 60_000);
    if (fireAt.getTime() <= now + PAST_TIME_BUFFER_MS) continue;
    if (fireAt.getTime() > now + horizonMs) continue;
    const id = reminderId(startMs, leadMinutes);
    const duplicate = seen.get(id);
    if (duplicate) {
      for (const source of event.sources ?? []) {
        if (!duplicate.sources.includes(source)) duplicate.sources.push(source);
      }
      continue;
    }
    const reminder: PlannedReminder = {
      ...meetingReminderContent(event.summary, leadMinutes, event.meetingLink, callAudio),
      id,
      fireAt,
      meetingLink: event.meetingLink,
      sources: [...(event.sources ?? [])],
      extra: buildReminderExtra({
        meetingLink: event.meetingLink,
        id: event.id,
        source: event.source,
        title: event.summary,
        start: event.start,
        attendees: event.attendees,
      }),
    };
    seen.set(id, reminder);
    planned.push(reminder);
  }
  planned.sort((a, b) => a.fireAt.getTime() - b.fireAt.getTime());
  return planned.slice(0, cap);
}

/**
 * What the native background refresh (`tauri-plugin-eventkit` BackgroundReminderRefresh.swift,
 * a `BGAppRefreshTask` with no webview) reads from `UserDefaults` to do what this scheduler does
 * for the EventKit events: the lead time and on/off, the category ids and copy templates, and
 * which pending reminder ids came from which source.
 *
 * The source split exists because that task can read only EventKit. It may cancel a stale
 * reminder only if it is EventKit's (`eventKitIds`), and must never cancel one for a Google or
 * Outlook event (`otherIds`). A reminder that both kinds of source produced (the same meeting on
 * two calendars) counts as `otherIds`, i.e. it is not cancelled natively. Ids are the notification
 * ids `planReminders` makes, which the native planner reproduces exactly.
 */
export interface ReminderStorePayload {
  version: 1;
  enabled: boolean;
  leadMinutes: number | null;
  /** Skjald may read the device's calendars (not switched off, permission granted). */
  appleEnabled: boolean;
  categoryCall: string;
  categoryRoom: string;
  /** Title templates: `{title}` and `{n}` slots. */
  titleNow: string;
  titleOne: string;
  titleMany: string;
  bodyCall: string;
  bodyRoom: string;
  eventKitIds: number[];
  otherIds: number[];
  /** Apple calendars that are off (the person's choice or their kind's default). */
  excludedCalendarIds: string[];
  /** Apple calendars that are on although their kind is off by default (subscribed, birthdays). */
  includedCalendarIds: string[];
}

export function buildReminderStorePayload(input: {
  leadMinutes: number | null;
  appleEnabled: boolean;
  planned: readonly PlannedReminder[];
  /** The device's calendars with their effective choice; omitted when not known. */
  calendars?: readonly AppleCalendar[];
  /** This build can capture call audio: the native refresh then uses the matching call body. */
  callAudio?: boolean;
}): ReminderStorePayload {
  const other = new Set<number>();
  const eventKit = new Set<number>();
  for (const reminder of input.planned) {
    // A reminder with no known source is treated as "other": never cancelled natively.
    if (reminder.sources.some((source) => source !== 'apple') || reminder.sources.length === 0) other.add(reminder.id);
    else eventKit.add(reminder.id);
  }
  return {
    version: 1,
    enabled: input.leadMinutes !== null,
    leadMinutes: input.leadMinutes,
    appleEnabled: input.appleEnabled,
    categoryCall: MEETING_REMINDER_ACTION_TYPE_CALL_ID,
    categoryRoom: MEETING_REMINDER_ACTION_TYPE_ROOM_ID,
    // Derived from the real title function so the copy cannot drift.
    titleNow: meetingReminderTitle('{title}', 0),
    titleOne: meetingReminderTitle('{title}', 1).replace(' 1 ', ' {n} '),
    titleMany: meetingReminderTitle('{title}', 2).replace(' 2 ', ' {n} '),
    bodyCall: input.callAudio ? REMINDER_BODY_CALL_WITH_AUDIO : REMINDER_BODY_CALL,
    bodyRoom: REMINDER_BODY_ROOM,
    eventKitIds: [...eventKit].sort((a, b) => a - b),
    otherIds: [...other].sort((a, b) => a - b),
    ...nativeCalendarSelection(input.calendars ?? []),
  };
}

/** Writes the store for the native refresh and (re)asks iOS for its next run. Best effort. */
async function writeReminderStore(payload: ReminderStorePayload): Promise<void> {
  try {
    await invoke('eventkit_set_reminder_config', { config: payload });
  } catch (error) {
    console.warn('[calendarReminders] failed to write the background refresh store:', error);
  }
}

let inFlight: Promise<void> | null = null;
let rerun = false;

/**
 * Fetches upcoming calendar events and (re)schedules one local notification per event, at
 * the lead time chosen in Settings (Off / 5 / 10 / 15 minutes), for everything starting in
 * the next 48 hours - events with a video link get the "record it" prompt, events without
 * get the "record the room" prompt. The notifications are the OS's, so they fire with the app
 * closed. Safe to call repeatedly: already-scheduled reminders are left alone, and reminders
 * for events that no longer appear (past, moved, deleted, reminders turned off or a different
 * lead chosen) are canceled. Calls that overlap are folded into one follow-up run.
 *
 * Background: this runs in the webview, which only runs while the app does, so the list is
 * refreshed when the app opens, returns to the front, a calendar is connected or disconnected,
 * or the reminder setting changes. Between those, a native `BGAppRefreshTask`
 * (`tauri-plugin-eventkit` BackgroundReminderRefresh.swift) re-plans the *Apple Calendar*
 * (EventKit) events with a Swift port of `planReminders` whenever iOS grants it a run (no
 * guarantee; typically a few times a day). It cannot see Google / Outlook, whose OAuth lives in
 * the Rust core, so an event added there while Skjald is closed is still picked up only on the
 * next open. Each run writes the store that task reads (`buildReminderStorePayload`).
 *
 * This scheduler has the full view of every source, so it cancels any pending reminder that is
 * no longer wanted, including ones the native task scheduled (same ids, so no duplicates). The
 * native task, with only the EventKit view, cancels solely EventKit-sourced ones.
 *
 * This app doesn't schedule any other kind of notification today, so every currently
 * `pending()` notification is assumed to belong to this scheduler - if that changes, this
 * dedupe/cancel logic will need to filter by id namespace instead.
 */
export function scheduleCalendarReminders(): Promise<void> {
  if (inFlight) {
    rerun = true;
    return inFlight;
  }
  inFlight = (async () => {
    try {
      do {
        rerun = false;
        await runSchedule();
      } while (rerun);
    } finally {
      inFlight = null;
    }
  })();
  return inFlight;
}

async function runSchedule(): Promise<void> {
  installUnhandledRejectionLogger();

  const settings = await notificationSettingsService.getSettings().catch((error) => {
    console.warn('[calendarReminders] failed to load notification settings:', error);
    return null;
  });
  if (!settings) {
    return;
  }
  const leadMinutes = reminderLeadMinutes(settings.notification_preferences);
  const appleEnabled = await appleCalendarService.status().then(appleCalendarConnected).catch(() => false);
  const calendars = appleEnabled ? await appleCalendarService.calendars().catch(() => []) : [];
  const callAudio = (await callAudioService.status()).supported;
  if (leadMinutes === null) {
    const stale = await pending().catch(() => []);
    if (stale.length > 0) {
      await cancel(stale.map((n) => n.id)).catch(() => {});
    }
    await writeReminderStore(buildReminderStorePayload({ leadMinutes, appleEnabled, planned: [], calendars, callAudio }));
    return;
  }

  const events = await fetchPendingEvents();
  const planned = planReminders(events, leadMinutes, Date.now(), SCHEDULE_HORIZON_MS, MAX_SCHEDULED_REMINDERS, callAudio);
  const desired = new Map(planned.map((r) => [r.id, r]));

  const alreadyPending = await pending().catch((error) => {
    console.warn('[calendarReminders] failed to read pending notifications:', error);
    return [];
  });
  const alreadyPendingIds = new Set(alreadyPending.map((n) => n.id));

  const stalePendingIds = alreadyPending.filter((n) => !desired.has(n.id)).map((n) => n.id);
  if (stalePendingIds.length > 0) {
    await cancel(stalePendingIds).catch((error) => {
      console.warn('[calendarReminders] failed to cancel stale reminders:', error);
    });
  }

  for (const [id, reminder] of desired) {
    if (alreadyPendingIds.has(id)) {
      continue;
    }
    sendNotification({
      id,
      title: reminder.title,
      body: reminder.body,
      schedule: Schedule.at(toBuggyIosScheduleDate(reminder.fireAt)),
      actionTypeId: reminder.actionTypeId,
      extra: reminder.extra,
    });
  }

  await writeReminderStore(buildReminderStorePayload({ leadMinutes, appleEnabled, planned, calendars, callAudio }));
}

/** Fired by the calendar services after a calendar is connected or disconnected. */
export const CALENDAR_CHANGED_EVENT = 'skjald:calendar-changed';

let rescheduleTriggersInstalled = false;

/**
 * Re-runs the scheduler when a calendar is connected or disconnected and whenever the app
 * comes back to the front (iPhone's shell does the latter itself; this covers the iPad,
 * which has no shell). Idempotent.
 */
function installRescheduleTriggers(): void {
  if (rescheduleTriggersInstalled || typeof window === 'undefined') return;
  rescheduleTriggersInstalled = true;
  const run = () => {
    scheduleCalendarReminders().catch((error) => {
      console.warn('[calendarReminders] reschedule failed:', error);
    });
  };
  window.addEventListener(CALENDAR_CHANGED_EVENT, run);
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') run();
  });
}
