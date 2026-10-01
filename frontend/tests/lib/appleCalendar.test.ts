import { describe, expect, test } from 'bun:test';
import { appleCalendarConnected, appleCalendarProblem } from '../../src/services/appleCalendarService';
import { calendarValue } from '../../src/components/settings/model';

describe('appleCalendarConnected', () => {
  test('needs support, iOS permission and the preference not switched off', () => {
    expect(appleCalendarConnected(null)).toBe(false);
    expect(appleCalendarConnected({ supported: false })).toBe(false);
    expect(appleCalendarConnected({ supported: true, state: 'not_determined', enabled: true })).toBe(false);
    expect(appleCalendarConnected({ supported: true, state: 'denied', enabled: true })).toBe(false);
    expect(appleCalendarConnected({ supported: true, state: 'authorized', enabled: false })).toBe(false);
    expect(appleCalendarConnected({ supported: true, state: 'authorized', enabled: true })).toBe(true);
    // The preference is on until someone turns it off.
    expect(appleCalendarConnected({ supported: true, state: 'authorized' })).toBe(true);
  });
});

describe('appleCalendarProblem', () => {
  test('says what is wrong only when iOS is the reason', () => {
    expect(appleCalendarProblem(null)).toBeNull();
    expect(appleCalendarProblem({ supported: false })).toBeNull();
    expect(appleCalendarProblem({ supported: true, state: 'authorized' })).toBeNull();
    expect(appleCalendarProblem({ supported: true, state: 'not_determined' })).toBeNull();
    expect(appleCalendarProblem({ supported: true, state: 'denied' })).toContain('Settings');
    expect(appleCalendarProblem({ supported: true, state: 'restricted' })).toContain('restricted');
    expect(appleCalendarProblem({ supported: true, state: 'write_only' })).toContain('full access');
  });
});

describe('the Meetings row value', () => {
  test('names Apple first when it is connected', () => {
    expect(calendarValue(['Apple', 'Google'])).toBe('Apple, Google');
  });
});

describe('device-aware problem copy', () => {
  test('names the Mac and its System Settings path', () => {
    expect(appleCalendarProblem({ supported: true, state: 'denied' }, 'Mac')).toContain('System Settings › Privacy & Security › Calendars');
    expect(appleCalendarProblem({ supported: true, state: 'restricted' }, 'Mac')).toContain('this Mac');
    expect(appleCalendarProblem({ supported: true, state: 'restricted' }, 'iPad')).toContain('this iPad');
    expect(appleCalendarProblem({ supported: true, state: 'denied' }, 'phone')).toContain('Settings › Skjald');
  });
});
