import { describe, expect, test } from 'bun:test';

import { ghostClock, hearingLabel, recordingStatusLabel } from '../../src/lib/recordingFace';

describe('recording screen wording', () => {
  test('the status pill', () => {
    expect(recordingStatusLabel(false, false)).toBe('Recording');
    expect(recordingStatusLabel(true, false)).toBe('Paused');
    expect(recordingStatusLabel(true, true)).toBe('Paused by a call');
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

