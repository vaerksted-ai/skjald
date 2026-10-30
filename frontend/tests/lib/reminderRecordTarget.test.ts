import { describe, expect, test } from 'bun:test';

import { planReminders, type PendingEvent } from '../../src/lib/calendarReminders';
import { freshPendingAction } from '../../src/lib/pendingReminderAction';
import {
  PENDING_TTL_MS,
  REMINDER_MAX_ATTENDEES,
  REMINDER_NAME_MAX,
  REMINDER_TITLE_MAX,
  buildReminderExtra,
  capAttendees,
  nextRecordingTarget,
  parseReminderExtra,
  pickEventForNow,
  recordingStartOptions,
  targetFromEvent,
} from '../../src/lib/reminderRecordTarget';

const NOW = Date.parse('2026-10-01T08:00:00Z');

describe('the reminder carries which meeting Record is for', () => {
  test('payload for a linked event: strings only, with the keys the Swift port also writes', () => {
    // The same event and strings are pinned in SkjaldReminderTests/logic.swift.
    const extra = buildReminderExtra({
      meetingLink: 'https://zoom.us/j/1',
      id: 'ek-1',
      source: 'apple',
      title: 'Standup',
      start: new Date('2026-10-01T09:00:00Z'),
      attendees: ['Mette', '  Jonas  ', '   ', 'Søren/Ø'],
    });
    expect(extra).toEqual({
      meetingLink: 'https://zoom.us/j/1',
      eventId: 'ek-1',
      source: 'apple',
      title: 'Standup',
      start: '2026-10-01T09:00:00Z',
      attendees: '["Mette","Jonas","Søren/Ø"]',
    });
    expect(Object.values(extra).every((v) => typeof v === 'string')).toBe(true);
  });

  test('without an identity the id and source are left out; an unknown source is not linked', () => {
    const anon = buildReminderExtra({ meetingLink: null, title: 'Walk', start: new Date('2026-10-01T09:00:00Z') });
    expect(anon).toEqual({ meetingLink: '', title: 'Walk', start: '2026-10-01T09:00:00Z', attendees: '[]' });
    const odd = buildReminderExtra({ meetingLink: null, id: 'x', source: 'notion' as never, title: 't', start: new Date(NOW) });
    expect(odd.eventId).toBeUndefined();
  });

  test('the payload stays small: at most 8 names of 40 characters, a title of 120', () => {
    const names = Array.from({ length: 12 }, (_, i) => `n${i}${'x'.repeat(60)}`);
    const capped = capAttendees(names);
    expect(capped).toHaveLength(REMINDER_MAX_ATTENDEES);
    expect(capped.every((n) => Array.from(n).length <= REMINDER_NAME_MAX)).toBe(true);
    const extra = buildReminderExtra({ meetingLink: null, title: 't'.repeat(500), start: new Date(NOW) });
    expect(Array.from(extra.title)).toHaveLength(REMINDER_TITLE_MAX);
    // Not split in the middle of a character.
    expect(capAttendees(['😀'.repeat(60)])[0]).toBe('😀'.repeat(REMINDER_NAME_MAX));
  });

  test('planReminders puts the target in the notification, keeping ids and copy', () => {
    const base: PendingEvent = {
      summary: 'Standup',
      start: new Date('2026-10-01T09:00:00Z'),
      meetingLink: null,
      sources: ['apple'],
    };
    const plain = planReminders([base], 5, NOW)[0];
    const linked = planReminders([{ ...base, id: 'ek-1', source: 'apple', attendees: ['Mette'] }], 5, NOW)[0];
    // Same id, title and body whether or not the event has an identity.
    expect(linked.id).toBe(plain.id);
    expect(linked.id).toBe(1001372701);
    expect(linked.title).toBe('Standup starts in 5 minutes');
    expect(linked.body).toBe(plain.body);
    expect(linked.extra).toMatchObject({ eventId: 'ek-1', source: 'apple', title: 'Standup', attendees: '["Mette"]' });
    expect(plain.extra.eventId).toBeUndefined();
  });

  test('a duplicate keeps the first event\'s target', () => {
    const at = new Date('2026-10-01T09:00:00Z');
    const planned = planReminders(
      [
        { summary: 'Standup', start: at, meetingLink: null, sources: ['apple'], id: 'ek-1', source: 'apple' },
        { summary: 'Standup', start: at, meetingLink: null, sources: ['google'], id: 'g-1', source: 'google' },
      ],
      5,
      NOW,
    );
    expect(planned).toHaveLength(1);
    expect(planned[0].extra.eventId).toBe('ek-1');
  });
});

describe('what Record reads back', () => {
  test('round trip', () => {
    const extra = buildReminderExtra({
      meetingLink: null,
      id: 'g-9',
      source: 'google',
      title: 'Roadmap',
      start: new Date('2026-10-01T09:00:00Z'),
      attendees: ['Mette', 'Jonas'],
    });
    expect(parseReminderExtra(extra)).toEqual({
      id: 'g-9',
      source: 'google',
      title: 'Roadmap',
      start: '2026-10-01T09:00:00Z',
      attendees: ['Mette', 'Jonas'],
    });
  });

  test('a reminder from an older build, or garbage, is no target', () => {
    expect(parseReminderExtra({ meetingLink: 'https://zoom.us/j/1' })).toBeNull();
    expect(parseReminderExtra(undefined)).toBeNull();
    expect(parseReminderExtra({ title: '   ' })).toBeNull();
  });

  test('bad pieces are dropped without losing the rest', () => {
    const parsed = parseReminderExtra({ title: 'T', eventId: 'x', source: 'notion', attendees: 'not json' });
    expect(parsed).toEqual({ id: null, source: null, title: 'T', start: '', attendees: [] });
    expect(parseReminderExtra({ title: 'T', eventId: 'x', source: 'apple', attendees: '[1,"A"]' })?.attendees).toEqual(['A']);
    // An id without a source (or the reverse) links nothing.
    expect(parseReminderExtra({ title: 'T', eventId: 'x' })?.id).toBeNull();
  });
});

describe('event -> recording start options', () => {
  const fallback = 'Meeting - Oct 1, 09:00';

  test('no target: the usual default title and no link', () => {
    expect(recordingStartOptions(null, fallback)).toEqual({ title: fallback, calendarEvent: null, attendees: [] });
  });

  test('a linked event: its title, its identity, its attendees', () => {
    const target = targetFromEvent({
      id: 'ek-1',
      source: 'apple',
      summary: '  Roadmap review ',
      start: '2026-10-01T09:00:00Z',
      attendees: ['Mette', 'Jonas'],
    });
    expect(recordingStartOptions(target, fallback)).toEqual({
      title: 'Roadmap review',
      calendarEvent: { id: 'ek-1', source: 'apple' },
      attendees: ['Mette', 'Jonas'],
    });
  });

  test('an event with no id still titles the recording and fills the consent list, but links nothing', () => {
    const target = targetFromEvent({ summary: 'Walk', start: '2026-10-01T09:00:00Z', attendees: ['Mette'] });
    expect(recordingStartOptions(target, fallback)).toEqual({ title: 'Walk', calendarEvent: null, attendees: ['Mette'] });
  });

  test('an empty title falls back', () => {
    const target = targetFromEvent({ id: 'x', source: 'google', summary: '  ', start: '', attendees: [] });
    expect(recordingStartOptions(target, fallback).title).toBe(fallback);
  });

  test('the notification path and the Home pill agree on the same event', () => {
    const fromNotification = parseReminderExtra(
      buildReminderExtra({ meetingLink: null, id: 'ek-1', source: 'apple', title: 'Standup', start: new Date('2026-10-01T09:00:00Z'), attendees: ['Mette'] }),
    );
    const fromHome = targetFromEvent({ id: 'ek-1', source: 'apple', summary: 'Standup', start: '2026-10-01T09:00:00Z', attendees: ['Mette'] });
    expect(recordingStartOptions(fromNotification, fallback)).toEqual(recordingStartOptions(fromHome, fallback));
  });
});

describe('the pending target for the next start', () => {
  const target = targetFromEvent({ id: 'ek-1', source: 'apple', summary: 'Standup', start: '', attendees: [] });

  test('is taken once', () => {
    nextRecordingTarget.set(target, 1000);
    expect(nextRecordingTarget.peek(2000)).toEqual(target);
    expect(nextRecordingTarget.take(2000)).toEqual(target);
    expect(nextRecordingTarget.take(2000)).toBeNull();
  });

  test('goes stale, so a Record that never started cannot title a later take', () => {
    nextRecordingTarget.set(target, 1000);
    expect(nextRecordingTarget.take(1000 + PENDING_TTL_MS + 1)).toBeNull();
  });

  test('setting null clears it', () => {
    nextRecordingTarget.set(target, 1000);
    nextRecordingTarget.set(null);
    expect(nextRecordingTarget.take(1000)).toBeNull();
  });
});

describe('the Record tap that launched the app', () => {
  const now = Date.parse('2026-10-01T09:00:00Z');
  const stored = (over: Record<string, unknown> = {}) => ({
    actionId: 'record',
    extra: { title: 'Standup', eventId: 'ek-1', n: 3 },
    at: now / 1000 - 5,
    ...over,
  });

  test('a fresh stored action is kept, with string extras only', () => {
    expect(freshPendingAction(stored(), now)).toEqual({ actionId: 'record', extra: { title: 'Standup', eventId: 'ek-1' } });
  });

  test('a stale, future or malformed one is ignored', () => {
    expect(freshPendingAction(stored({ at: now / 1000 - 6 * 60 }), now)).toBeNull();
    expect(freshPendingAction(stored({ at: now / 1000 + 600 }), now)).toBeNull();
    expect(freshPendingAction(stored({ actionId: '' }), now)).toBeNull();
    expect(freshPendingAction(stored({ at: 'x' }), now)).toBeNull();
    expect(freshPendingAction(null, now)).toBeNull();
    expect(freshPendingAction({}, now)).toBeNull();
  });
});

describe('Record pressed by hand picks the meeting on the calendar now', () => {
  const at = (iso: string) => Date.parse(iso);
  const ev = (summary: string, start: string, end: string) => ({ summary, start, end, attendees: ['Hanna'] });
  const now = at('2026-10-28T13:05:00Z');

  test('a meeting that started five minutes ago, or starts in ten, counts', () => {
    expect(pickEventForNow([ev('Running', '2026-10-28T13:00:00Z', '2026-10-28T13:45:00Z')], now)?.summary).toBe('Running');
    expect(pickEventForNow([ev('Soon', '2026-10-28T13:15:00Z', '2026-10-28T14:00:00Z')], now)?.summary).toBe('Soon');
  });

  test('over, too far ahead and all-day entries do not', () => {
    expect(pickEventForNow([ev('Over', '2026-10-28T12:00:00Z', '2026-10-28T13:00:00Z')], now)).toBeNull();
    expect(pickEventForNow([ev('Later', '2026-10-28T13:30:00Z', '2026-10-28T14:00:00Z')], now)).toBeNull();
    expect(pickEventForNow([ev('Holiday', '2026-10-28T00:00:00Z', '2026-10-29T00:00:00Z')], now)).toBeNull();
  });

  test('with two, the one that started last wins', () => {
    const picked = pickEventForNow(
      [ev('Early', '2026-10-28T12:30:00Z', '2026-10-28T13:30:00Z'), ev('Later', '2026-10-28T13:00:00Z', '2026-10-28T13:45:00Z')],
      now,
    );
    expect(picked?.summary).toBe('Later');
  });
});
