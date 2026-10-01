import { describe, expect, test } from 'bun:test';

import { ghostClock, hearingLabel, markHint, markPinX, recordingStatusLabel } from '../../src/lib/recordingFace';

describe('recording screen wording', () => {
  test('the status pill', () => {
    expect(recordingStatusLabel(false, false)).toBe('Recording');
    expect(recordingStatusLabel(true, false)).toBe('Paused');
    expect(recordingStatusLabel(true, true)).toBe('Paused by a call');
  });

  test('the hint counts moments', () => {
    expect(markHint(0)).toBe('Tap the wave to mark a moment');
    expect(markHint(1)).toBe('1 moment marked');
    expect(markHint(3)).toBe('3 moments marked');
  });

  test('the hearing label uses the real languages, or just where it runs', () => {
    expect(hearingLabel(['da', 'en'], 'on device')).toBe('DA · EN · on device');
    expect(hearingLabel([], 'on this iPad')).toBe('on this iPad');
  });
});

describe('the counter ghost', () => {
  test('lights every digit and keeps the colons', () => {
    expect(ghostClock('12:41')).toBe('88:88');
    expect(ghostClock('1:02:41')).toBe('8:88:88');
  });
});

describe('markPinX', () => {
  test('stays inside the wave and apart for pins dropped at the same second', () => {
    for (let i = 0; i < 40; i++) {
      const x = markPinX(i * 13.7, i);
      expect(x).toBeGreaterThanOrEqual(6);
      expect(x).toBeLessThan(94);
    }
    expect(markPinX(10, 0)).not.toBe(markPinX(10, 1));
  });
});
