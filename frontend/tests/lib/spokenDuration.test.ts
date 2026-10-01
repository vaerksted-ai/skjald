import { describe, expect, test } from 'bun:test';
import { minuteAnnouncement, spokenDuration } from '../../src/lib/spokenDuration';

describe('spokenDuration', () => {
  test('says seconds below a minute, and drops them once an hour has passed', () => {
    expect(spokenDuration(0)).toBe('0 seconds');
    expect(spokenDuration(1)).toBe('1 second');
    expect(spokenDuration(724)).toBe('12 minutes 4 seconds');
    expect(spokenDuration(60)).toBe('1 minute');
    expect(spokenDuration(3725)).toBe('1 hour 2 minutes');
    expect(spokenDuration(7200)).toBe('2 hours');
  });
});

describe('minuteAnnouncement', () => {
  test('is silent until a full minute, then once per minute', () => {
    expect(minuteAnnouncement(59)).toBe('');
    expect(minuteAnnouncement(60)).toBe('Recording, 1 minute');
    expect(minuteAnnouncement(119)).toBe('Recording, 1 minute');
    expect(minuteAnnouncement(120)).toBe('Recording, 2 minutes');
  });
});
