import { describe, expect, test } from 'bun:test';
import { mergeDuplicateEvents } from '../../src/services/calendarEvents';
import type { UpcomingCalendarEvent } from '../../src/services/calendarService';

const event = (over: Partial<UpcomingCalendarEvent> = {}): UpcomingCalendarEvent => ({
  summary: 'Standup',
  start: '2026-10-02T08:00:00Z',
  end: '2026-10-02T08:30:00Z',
  calendar_link: null,
  meeting_link: null,
  location: null,
  attendees: [],
  ...over,
});

describe('mergeDuplicateEvents', () => {
  test('the same meeting from two sources is one entry, and the first source wins', () => {
    const apple = event({ attendees: ['Mette'] });
    const google = event({ calendar_link: 'https://cal/1', meeting_link: 'https://meet.google.com/x', attendees: ['mette', 'Jonas'] });
    const merged = mergeDuplicateEvents([apple, google]);
    expect(merged).toHaveLength(1);
    // Filled in from the copy; names are not repeated whatever their case.
    expect(merged[0].calendar_link).toBe('https://cal/1');
    expect(merged[0].meeting_link).toBe('https://meet.google.com/x');
    expect(merged[0].attendees).toEqual(['Mette', 'Jonas']);
  });

  test('the first source keeps what it already has', () => {
    const merged = mergeDuplicateEvents([event({ location: 'Kitchen' }), event({ location: 'Room 2' })]);
    expect(merged[0].location).toBe('Kitchen');
  });

  test('title case and spacing do not make a different meeting', () => {
    expect(mergeDuplicateEvents([event({ summary: 'Design  Review' }), event({ summary: 'design review ' })])).toHaveLength(1);
  });

  test('the same title at another time, or another title at the same time, stay apart', () => {
    expect(mergeDuplicateEvents([event(), event({ start: '2026-10-02T09:00:00Z' })])).toHaveLength(2);
    expect(mergeDuplicateEvents([event(), event({ summary: 'Retro' })])).toHaveLength(2);
  });

  test('a start a few seconds apart in the same minute is the same meeting', () => {
    expect(mergeDuplicateEvents([event(), event({ start: '2026-10-02T08:00:30Z' })])).toHaveLength(1);
  });

  test('does not change the events it is given', () => {
    const apple = event({ attendees: ['Mette'] });
    mergeDuplicateEvents([apple, event({ attendees: ['Jonas'] })]);
    expect(apple.attendees).toEqual(['Mette']);
  });
});
