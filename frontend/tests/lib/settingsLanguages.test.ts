import { describe, expect, test } from 'bun:test';

import {
  OUTCOME_OTHER,
  SAME_AS_MEETING,
  outcomeChipCode,
  outcomeChips,
  outcomeLanguageOptions,
  spokenLanguageValue,
} from '../../src/components/settings/languages';

describe('outcome language', () => {
  test('null is Auto and the four options keep the prototype labels', () => {
    const { options, value } = outcomeChips(null);
    expect(value).toBe('auto');
    expect(options.map((o) => o.label)).toEqual(['Auto', 'Dansk', 'English', 'Deutsch', 'Other…']);
  });

  test('one of the four is selected by its own option', () => {
    expect(outcomeChips('da').value).toBe('da');
    expect(outcomeChips('de').value).toBe('de');
  });

  test('another language takes the fifth option and shows its name', () => {
    const { options, value } = outcomeChips('fr');
    expect(value).toBe(OUTCOME_OTHER);
    expect(options[options.length - 1]).toEqual({ value: OUTCOME_OTHER, label: 'French' });
  });

  test('an option maps back to its language; the fifth opens the list', () => {
    expect(outcomeChipCode('auto')).toBeNull();
    expect(outcomeChipCode('en')).toBe('en');
    expect(outcomeChipCode(OUTCOME_OTHER)).toBeUndefined();
  });
});

describe('the radio list', () => {
  test('Auto reads "Same as the meeting", as the prototype has it', () => {
    const rows = outcomeLanguageOptions(outcomeChips(null).options);
    expect(rows.map((r) => r.label)).toEqual([SAME_AS_MEETING, 'Dansk', 'English', 'Deutsch', 'Other…']);
    expect(SAME_AS_MEETING).toBe('Same as the meeting');
  });

  test('"Other…" says it opens the full list; a chosen language does not', () => {
    expect(outcomeLanguageOptions(outcomeChips(null).options)[4].description).toBe('Pick from the full list.');
    const french = outcomeLanguageOptions(outcomeChips('fr').options)[4];
    expect(french.label).toBe('French');
    expect(french.description).toBeUndefined();
  });
});

describe('the spoken language value', () => {
  test('Auto while transcription follows whoever speaks', () => {
    expect(spokenLanguageValue('auto')).toBe('Auto');
  });

  test('a pinned language shows its name, so Danish is not read as Auto', () => {
    expect(spokenLanguageValue('da')).toBe('Danish');
    expect(spokenLanguageValue('en')).toBe('English');
    expect(spokenLanguageValue('de')).toBe('German');
  });
});
