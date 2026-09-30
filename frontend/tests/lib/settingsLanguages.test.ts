import { describe, expect, test } from 'bun:test';

import {
  OUTCOME_OTHER,
  outcomeChipCode,
  outcomeChips,
  quickSelectLine,
  quickSelectOptions,
  spokenLanguageDescription,
  spokenLanguageLabel,
  spokenLanguageOptions,
  vocabularyDescription,
} from '../../src/components/settings/languages';

const LANGUAGES = [
  { code: 'auto', name: 'Auto Detect (Original Language)' },
  { code: 'auto-translate', name: 'Auto Detect (Translate to English)' },
  { code: 'en', name: 'English' },
  { code: 'da', name: 'Danish' },
  { code: 'de', name: 'German' },
];

describe('spoken language', () => {
  test('auto-detect reads as the prototype does', () => {
    expect(spokenLanguageLabel('auto', LANGUAGES)).toBe('Auto-detect');
    expect(spokenLanguageDescription('auto', LANGUAGES)).toBe(
      'Follows whoever is talking, including switches mid-sentence.',
    );
  });

  test('translate and a named language say what they do', () => {
    expect(spokenLanguageLabel('auto-translate', LANGUAGES)).toBe('Auto-detect, write in English');
    expect(spokenLanguageDescription('auto-translate', LANGUAGES)).toContain('in English');
    expect(spokenLanguageLabel('da', LANGUAGES)).toBe('Danish');
    expect(spokenLanguageDescription('da', LANGUAGES)).toBe('New recordings are transcribed in Danish.');
  });

  test('an unknown code falls back to the code', () => {
    expect(spokenLanguageLabel('xx', LANGUAGES)).toBe('xx');
  });

  test('the picker lists the automatic modes first, then A to Z', () => {
    expect(spokenLanguageOptions(LANGUAGES).map((o) => o.value)).toEqual(['auto', 'auto-translate', 'da', 'en', 'de']);
    expect(spokenLanguageOptions(LANGUAGES).map((o) => o.label)).toEqual([
      'Auto-detect',
      'Auto-detect, write in English',
      'Danish',
      'English',
      'German',
    ]);
  });
});

describe('quick-select languages', () => {
  test('offers neither the automatic modes nor the default', () => {
    expect(quickSelectOptions(LANGUAGES, 'da').map((o) => o.value)).toEqual(['en', 'de']);
  });

  test('summarises the list, or says it is empty', () => {
    expect(quickSelectLine([], LANGUAGES)).toBe('None added yet');
    expect(quickSelectLine(['de', 'en'], LANGUAGES)).toBe('German, English');
  });
});

describe('write outcomes in', () => {
  test('null is Auto and the four chips keep the prototype labels', () => {
    const { options, value } = outcomeChips(null);
    expect(value).toBe('auto');
    expect(options.map((o) => o.label)).toEqual(['Auto', 'Dansk', 'English', 'Deutsch', 'Other…']);
  });

  test('one of the four is selected by its own chip', () => {
    expect(outcomeChips('da').value).toBe('da');
    expect(outcomeChips('de').value).toBe('de');
  });

  test('another language takes the fifth chip and shows its name', () => {
    const { options, value } = outcomeChips('fr');
    expect(value).toBe(OUTCOME_OTHER);
    expect(options[options.length - 1]).toEqual({ value: OUTCOME_OTHER, label: 'French' });
  });

  test('a chip maps back to its language; the fifth opens the list', () => {
    expect(outcomeChipCode('auto')).toBeNull();
    expect(outcomeChipCode('en')).toBe('en');
    expect(outcomeChipCode(OUTCOME_OTHER)).toBeUndefined();
  });
});

describe('vocabularyDescription', () => {
  test('counts the words', () => {
    expect(vocabularyDescription(6)).toBe('6 names and terms the models should know');
    expect(vocabularyDescription(1)).toBe('1 name or term the models should know');
  });

  test('has a line before the count is known or when there are none', () => {
    expect(vocabularyDescription(null)).toBe('Names and terms the models should know.');
    expect(vocabularyDescription(0)).toBe('Names and terms the models should know.');
  });
});
