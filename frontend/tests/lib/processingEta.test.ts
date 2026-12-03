import { describe, expect, test } from 'bun:test';

import { formatDuration, progressText, secondsLeft } from '@/lib/processingEta';

describe('secondsLeft', () => {
  test('says nothing before there is a pace to go on', () => {
    expect(secondsLeft(null, null)).toBeNull();
    expect(secondsLeft({ percent: 10, at: 0 }, { percent: 12, at: 60_000 })).toBeNull();
    expect(secondsLeft({ percent: 10, at: 0 }, { percent: 40, at: 5_000 })).toBeNull();
  });

  test('extends the pace so far to the end', () => {
    // 30 points in 60 s: 60 left at 0.5 pt/s is 120 s.
    expect(secondsLeft({ percent: 10, at: 0 }, { percent: 40, at: 60_000 })).toBe(120);
  });
});

describe('formatDuration', () => {
  test('rounds up and picks the unit', () => {
    expect(formatDuration(0)).toBe('1 sec');
    expect(formatDuration(45)).toBe('45 sec');
    expect(formatDuration(61)).toBe('2 min');
    expect(formatDuration(3600)).toBe('1 h');
    expect(formatDuration(4800)).toBe('1 h 20 min');
  });
});

describe('progressText', () => {
  test('shows percent, elapsed and the estimate when there is one', () => {
    expect(progressText('Writing it up...', 40, 90_000, 120)).toBe('Writing it up... 40% · 2 min so far · about 2 min left');
    expect(progressText('Writing it up...', null, 20_000, null)).toBe('Writing it up... 20 sec so far');
  });
  test('never shows 100% while it is still running', () => {
    expect(progressText('x', 100, 1000, null)).toContain('99%');
  });
});
