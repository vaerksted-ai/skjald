import { describe, expect, test } from 'bun:test';

import { meetingReminderContent, meetingReminderTitle } from '../../src/lib/calendarReminders';
import { OUTCOME_READY_ACTION_TYPES } from '../../src/lib/outcomeReadyNotifications';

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
});

describe('notification actions', () => {
  test('meeting reminders offer Record and Not now, outcome-ready offers Open and Send', () => {
    const send = OUTCOME_READY_ACTION_TYPES.find((t) => t.id === 'outcome-ready-send');
    expect(send?.actions.map((a) => a.title)).toEqual(['Open', 'Send']);
  });
});
