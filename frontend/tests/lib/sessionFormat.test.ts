import { describe, expect, test } from 'bun:test';

import { correctedWordsLine, formatMoment, speakerInitial } from '../../src/components/session/sessionFormat';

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

describe('correctedWordsLine', () => {
  test('says how many words were corrected, singular for one', () => {
    expect(correctedWordsLine(1)).toBe('1 word corrected in this meeting.');
    expect(correctedWordsLine(3)).toBe('3 words corrected in this meeting.');
  });

  test('is nothing when no word was corrected', () => {
    expect(correctedWordsLine(0)).toBeNull();
    expect(correctedWordsLine(Number.NaN)).toBeNull();
  });
});
