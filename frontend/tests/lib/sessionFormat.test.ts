import { describe, expect, test } from 'bun:test';

import { formatMoment, speakerInitial } from '../../src/components/session/sessionFormat';

describe('formatMoment', () => {
  test('is mm:ss, with hours past the hour', () => {
    expect(formatMoment(0)).toBe('00:00');
    expect(formatMoment(1274.9)).toBe('21:14');
    expect(formatMoment(3725)).toBe('1:02:05');
  });

  test('is empty for an unknown moment', () => {
    expect(formatMoment(null)).toBe('');
    expect(formatMoment(-1)).toBe('');
    expect(formatMoment(Number.NaN)).toBe('');
  });
});

describe('speakerInitial', () => {
  test('is the first letter of a name, or what follows "Speaker"', () => {
    expect(speakerInitial('mette', true)).toBe('M');
    expect(speakerInitial('Speaker 3', false)).toBe('3');
    expect(speakerInitial('Speaker D', false)).toBe('D');
  });
});
