import { describe, expect, test } from 'bun:test';

import {
  MAX_SCHEDULED_REMINDERS,
  meetingReminderContent,
  meetingReminderTitle,
  planReminders,
} from '../../src/lib/calendarReminders';
import { OUTCOME_READY_ACTION_TYPES, outcomeReadySendActionTypes } from '../../src/lib/outcomeReadyNotifications';

describe('meeting reminder copy (prototype notifications)', () => {
  test('"Standup starts in 5 minutes", singular at one, "starts now" at the start', () => {
    expect(meetingReminderTitle('Standup', 5)).toBe('Standup starts in 5 minutes');
    expect(meetingReminderTitle('Standup', 1)).toBe('Standup starts in 1 minute');
    expect(meetingReminderTitle('Standup', 0)).toBe('Standup starts now');
  });

  test('an event with no link says to record the room from here', () => {
    const content = meetingReminderContent('Standup', 5, null);
    expect(content.title).toBe('Standup starts in 5 minutes');
    expect(content.body).toBe('No link on the invite, so record the room from here.');
  });

  test('an event with a link never promises the call: iPhone hears the room', () => {
    const content = meetingReminderContent('Kunde', 5, 'https://meet.google.com/abc-defg-hij');
    expect(content.title).toBe('Kunde starts in 5 minutes');
    expect(content.body).toContain('records the room, not the call audio');
  });

  test('in a build with call audio the reminder says how to add the call instead', () => {
    const content = meetingReminderContent('Kunde', 5, 'https://meet.google.com/abc-defg-hij', true);
    expect(content.body).not.toContain('not the call audio');
    expect(content.body).toContain('Capture call audio');
    // The room-only variant (no link) is true either way.
    expect(meetingReminderContent('Kunde', 5, null, true).body).toBe('No link on the invite, so record the room from here.');
  });
});

describe('notification actions', () => {
  test('meeting reminders offer Record and Not now; the outcome notification offers Open', () => {
    expect(OUTCOME_READY_ACTION_TYPES.map((t) => t.id)).toEqual(['outcome-ready-open']);
    expect(OUTCOME_READY_ACTION_TYPES[0].actions.map((a) => a.title)).toEqual(['Open']);
  });

  test('each enabled destination gets its own "Send to <name>" category', () => {
    const types = outcomeReadySendActionTypes([
      { id: 'a', name: 'Notion', url: 'https://x', enabled: true },
      { id: 'b', name: null, url: 'https://hook.example', enabled: true },
      { id: 'c', name: 'Off one', url: 'https://y', enabled: false },
    ]);
    expect(types.map((t) => t.id)).toEqual(['outcome-ready-send:a', 'outcome-ready-send:b']);
    expect(types[0].actions.map((a) => a.title)).toEqual(['Open', 'Send to Notion']);
    expect(types[1].actions[1].title).toBe('Send to https://hook.example');
  });
});

describe('planReminders (scheduled ahead)', () => {
  const now = Date.parse('2026-09-30T08:00:00Z');
  const at = (minutes: number) => new Date(now + minutes * 60_000);
  const event = (summary: string, minutes: number, link: string | null = null) => ({
    summary,
    start: at(minutes),
    meetingLink: link,
  });

  test('one reminder per event at the chosen lead, soonest first', () => {
    const plan = planReminders([event('Later', 120), event('Soon', 30)], 10, now);
    expect(plan.map((r) => r.title)).toEqual(['Soon starts in 10 minutes', 'Later starts in 10 minutes']);
    expect(plan[0].fireAt.getTime()).toBe(at(20).getTime());
  });

  test('skips reminders already due, and events past the horizon', () => {
    const plan = planReminders([event('Now', 5), event('Far', 60 * 72)], 10, now);
    expect(plan).toEqual([]);
  });

  test('caps the count so iOS never drops any silently', () => {
    const events = Array.from({ length: 100 }, (_, i) => event(`E${i}`, 30 + i));
    const plan = planReminders(events, 5, now);
    expect(plan.length).toBe(MAX_SCHEDULED_REMINDERS);
    expect(plan[0].title).toContain('E0');
  });

  test('ids are stable, so a rerun does not double-schedule', () => {
    const a = planReminders([event('X', 60)], 5, now);
    const b = planReminders([event('X', 60)], 5, now + 1000);
    expect(a[0].id).toBe(b[0].id);
    expect(planReminders([event('X', 60)], 10, now)[0].id).not.toBe(a[0].id);
  });
});
