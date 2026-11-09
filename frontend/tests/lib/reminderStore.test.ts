import { describe, expect, test } from 'bun:test';

import {
  REMINDER_BODY_CALL,
  REMINDER_BODY_CALL_WITH_AUDIO,
  buildReminderStorePayload,
  planReminders,
  type PendingEvent,
} from '../../src/lib/calendarReminders';

const NOW = Date.parse('2026-10-01T08:00:00Z');
const at = (iso: string, extra: Partial<PendingEvent> = {}): PendingEvent => ({
  summary: 'Standup',
  start: new Date(iso),
  meetingLink: null,
  sources: ['apple'],
  ...extra,
});

describe('background refresh store payload', () => {
  test('carries lead, categories and copy templates the native planner fills in', () => {
    const payload = buildReminderStorePayload({ leadMinutes: 10, appleEnabled: true, planned: [] });
    expect(payload).toMatchObject({
      version: 1,
      enabled: true,
      leadMinutes: 10,
      appleEnabled: true,
      categoryCall: 'meeting-reminder-call',
      categoryRoom: 'meeting-reminder-room',
      titleNow: '{title} starts now',
      titleOne: '{title} starts in {n} minute',
      titleMany: '{title} starts in {n} minutes',
      bodyCall: REMINDER_BODY_CALL,
      bodyRoom: 'No link on the invite, so record the room from here.',
    });
  });

  test('the call body follows whether the build can capture call audio', () => {
    expect(buildReminderStorePayload({ leadMinutes: 5, appleEnabled: true, planned: [], callAudio: true }).bodyCall).toBe(
      REMINDER_BODY_CALL_WITH_AUDIO,
    );
    const planned = planReminders([at('2026-10-01T09:00:00Z', { meetingLink: 'https://zoom.us/j/1' })], 10, NOW, undefined, undefined, true);
    expect(planned[0].body).toBe(REMINDER_BODY_CALL_WITH_AUDIO.replace('{platform}', 'Zoom'));
  });

  test('carries the calendar selection for the native task', () => {
    const calendars = [
      { id: 'w', title: 'Work', sourceTitle: 'iCloud', kind: 'caldav' as const, included: false },
      { id: 'h', title: 'Holidays', sourceTitle: 'Subscribed', kind: 'subscription' as const, included: true },
    ];
    const payload = buildReminderStorePayload({ leadMinutes: 5, appleEnabled: true, planned: [], calendars });
    expect(payload.excludedCalendarIds).toEqual(['w']);
    expect(payload.includedCalendarIds).toEqual(['h']);
    expect(buildReminderStorePayload({ leadMinutes: 5, appleEnabled: true, planned: [] }).excludedCalendarIds).toEqual([]);
  });

  test('reminders off writes enabled false', () => {
    const payload = buildReminderStorePayload({ leadMinutes: null, appleEnabled: true, planned: [] });
    expect(payload.enabled).toBe(false);
    expect(payload.leadMinutes).toBeNull();
  });

  test('splits ids by source so the native task never cancels a Google or Outlook reminder', () => {
    const planned = planReminders(
      [
        at('2026-10-01T09:00:00Z', { sources: ['apple'] }),
        at('2026-10-01T10:00:00Z', { sources: ['google'] }),
        at('2026-10-01T11:00:00Z', { sources: ['microsoft'] }),
      ],
      5,
      NOW,
    );
    const payload = buildReminderStorePayload({ leadMinutes: 5, appleEnabled: true, planned });
    expect(payload.eventKitIds).toEqual([planned[0].id]);
    expect([...payload.otherIds].sort()).toEqual([planned[1].id, planned[2].id].sort());
  });

  test('one meeting on Apple and Google counts as other: not cancelled natively', () => {
    const planned = planReminders(
      [at('2026-10-01T09:00:00Z', { sources: ['apple'] }), at('2026-10-01T09:00:00Z', { sources: ['google'] })],
      5,
      NOW,
    );
    expect(planned).toHaveLength(1);
    expect(planned[0].sources).toEqual(['apple', 'google']);
    const payload = buildReminderStorePayload({ leadMinutes: 5, appleEnabled: true, planned });
    expect(payload.eventKitIds).toEqual([]);
    expect(payload.otherIds).toEqual([planned[0].id]);
  });

  test('a reminder with no known source is never cancelled natively', () => {
    const planned = planReminders([at('2026-10-01T09:00:00Z', { sources: undefined })], 5, NOW);
    const payload = buildReminderStorePayload({ leadMinutes: 5, appleEnabled: false, planned });
    expect(payload.eventKitIds).toEqual([]);
    expect(payload.otherIds).toEqual(planned.map((p) => p.id));
  });

  test('ids are stable: the Swift planner test pins these same values', () => {
    const planned = planReminders(
      [at('2026-10-01T09:00:00Z'), at('2026-10-01T09:30:00Z', { meetingLink: 'https://zoom.us/j/1' })],
      5,
      NOW,
    );
    expect(planned.map((p) => p.id)).toEqual(PINNED_IDS);
  });
});

// Also pinned in frontend/src-tauri/gen/apple/SkjaldWatchTests/reminderLogic.swift (run by scripts/test-reminder-planner.sh).
const PINNED_IDS: number[] = [1001372701, 893028817];
