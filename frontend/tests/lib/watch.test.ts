import { describe, expect, test } from 'bun:test';

import {
  NO_WATCH,
  consentTally,
  everyoneAgreed,
  nextMeetingOf,
  showWatchSection,
  watchStatusDetail,
  watchStatusValue,
  type WatchStatus,
} from '../../src/lib/watch';
import { systemActionFor } from '../../src/lib/systemActions';

const watch = (patch: Partial<WatchStatus> = {}): WatchStatus => ({ ...NO_WATCH, supported: true, paired: true, installed: true, ...patch });

describe('the Apple Watch section', () => {
  test('shows only for a paired watch on a device that can talk to one', () => {
    expect(showWatchSection(null)).toBe(false);
    expect(showWatchSection(NO_WATCH)).toBe(false);
    expect(showWatchSection(watch({ paired: false }))).toBe(false);
    expect(showWatchSection(watch({ supported: false }))).toBe(false);
    expect(showWatchSection(watch())).toBe(true);
  });

  test('the Status value says paired, not installed or not paired', () => {
    expect(watchStatusValue(watch())).toBe('Paired');
    expect(watchStatusValue(watch({ installed: false }))).toBe('Not installed');
    expect(watchStatusValue(NO_WATCH)).toBe('Not paired');
  });

  test('the detail says range and what waits', () => {
    expect(watchStatusDetail(watch({ reachable: true }))).toBe('In range.');
    expect(watchStatusDetail(watch())).toBe('Not in range. Recordings wait on the watch.');
    expect(watchStatusDetail(watch({ reachable: true, queueCount: 1, queueBytes: 12_163_481 }))).toBe('In range. 1 recording waiting, 11.6 MB.');
    expect(watchStatusDetail(watch({ queueCount: 3 }))).toBe('Not in range. Recordings wait on the watch. 3 recordings waiting.');
    expect(watchStatusDetail(watch({ installed: false }))).toContain('install Skjald');
    expect(watchStatusDetail(NO_WATCH)).toBeUndefined();
  });
});

describe('the participant card the watch asked for', () => {
  const p = (name: string, agreed: boolean) => ({ name, agreed });

  test('counts who agreed', () => {
    expect(consentTally([])).toBeNull();
    expect(consentTally([p('a', true), p('b', false), p('c', true)])).toEqual({ agreed: 2, total: 3 });
  });

  test('the watch starts only when a non-empty card is fully agreed', () => {
    expect(everyoneAgreed([])).toBe(false);
    expect(everyoneAgreed([p('a', true), p('b', false)])).toBe(false);
    expect(everyoneAgreed([p('a', true), p('b', true)])).toBe(true);
  });
});

describe('system actions', () => {
  test('a mark or a stop needs a recording', () => {
    expect(systemActionFor('mark_requested', true)).toBe('mark');
    expect(systemActionFor('mark_requested', false)).toBe('ignore');
    expect(systemActionFor('stop_requested', true)).toBe('stop');
    expect(systemActionFor('stop_requested', false)).toBe('ignore');
  });

  test('a second Start while recording does nothing, and sending works any time', () => {
    expect(systemActionFor('start_requested', false)).toBe('start');
    expect(systemActionFor('start_requested', true)).toBe('ignore');
    expect(systemActionFor('send_last_requested', false)).toBe('send-last');
    expect(systemActionFor('send_last_requested', true)).toBe('send-last');
  });

  test('interruptions are not system actions', () => {
    expect(systemActionFor('interruption_began', true)).toBe('ignore');
    expect(systemActionFor('low_battery', true)).toBe('ignore');
  });
});

describe('the next meeting for the complication', () => {
  const ev = (summary: string, start: string, location: string | null = null) => ({ summary, start, location });
  const now = Date.parse('2026-09-30T09:41:00Z');

  test('picks the soonest that has not long started', () => {
    const next = nextMeetingOf([ev('Later', '2026-09-30T12:00:00Z'), ev('Design review', '2026-09-30T10:00:00Z', 'Studio 2')], now);
    expect(next).toEqual({ title: 'Design review', startMs: Date.parse('2026-09-30T10:00:00Z'), place: 'Studio 2' });
  });

  test('skips events that started more than five minutes ago, and unreadable dates', () => {
    expect(nextMeetingOf([ev('Old', '2026-09-30T09:00:00Z'), ev('Bad', 'soon')], now)).toBeNull();
    expect(nextMeetingOf([ev('Just started', '2026-09-30T09:38:00Z')], now)?.title).toBe('Just started');
    expect(nextMeetingOf([], now)).toBeNull();
  });
});
