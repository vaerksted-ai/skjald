import { describe, expect, test } from 'bun:test';

import {
  calendarNote,
  defaultIncluded,
  groupCalendarsBySource,
  nativeCalendarSelection,
  resolveIncluded,
  type AppleCalendar,
} from '../../src/lib/appleCalendars';

const cal = (id: string, title: string, sourceTitle: string, kind: AppleCalendar['kind'], included = defaultIncluded(kind)): AppleCalendar => ({
  id,
  title,
  sourceTitle,
  kind,
  included,
});

describe('which calendars count', () => {
  test('subscribed and birthday calendars are off by default, the rest on', () => {
    expect(defaultIncluded('subscription')).toBe(false);
    expect(defaultIncluded('birthday')).toBe(false);
    for (const kind of ['local', 'caldav', 'exchange']) expect(defaultIncluded(kind)).toBe(true);
    expect(defaultIncluded('something-new')).toBe(true);
  });

  test('an explicit choice always wins', () => {
    expect(resolveIncluded('subscription', true)).toBe(true);
    expect(resolveIncluded('caldav', false)).toBe(false);
    expect(resolveIncluded('subscription', undefined)).toBe(false);
    expect(resolveIncluded('caldav', null)).toBe(true);
  });

  test('notes only for the ones that are off by default', () => {
    expect(calendarNote('subscription')).toBe('Subscribed. Off by default.');
    expect(calendarNote('birthday')).toContain('Off by default');
    expect(calendarNote('caldav')).toBeNull();
  });
});

describe('grouping', () => {
  test('by account, alphabetical, unnamed last', () => {
    const groups = groupCalendarsBySource([
      cal('1', 'Work', 'iCloud', 'caldav'),
      cal('2', 'Home', 'iCloud', 'caldav'),
      cal('3', 'Holidays', '', 'subscription'),
      cal('4', 'me@x.org', 'Gmail', 'caldav'),
    ]);
    expect(groups.map((g) => g.source)).toEqual(['Gmail', 'iCloud', 'Other']);
    expect(groups[1].calendars.map((c) => c.title)).toEqual(['Home', 'Work']);
  });
});

describe('native selection', () => {
  test('lists the excluded ids and the default-off ones turned on', () => {
    const sel = nativeCalendarSelection([
      cal('b', 'Work', 'iCloud', 'caldav', false),
      cal('a', 'Sports', 'Subscribed', 'subscription', false),
      cal('c', 'Holidays', 'Subscribed', 'subscription', true),
      cal('d', 'Home', 'iCloud', 'caldav', true),
    ]);
    expect(sel).toEqual({ excludedCalendarIds: ['a', 'b'], includedCalendarIds: ['c'] });
  });
});
