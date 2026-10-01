import { describe, expect, test } from 'bun:test';

import { consentWordingFor } from '../../src/lib/consentWording';
import { heardLanguagesLabel, languageAutonym } from '../../src/lib/heardLanguages';

describe('consentWordingFor', () => {
  test('quotes the v4 prototype for Danmark, Deutschland and France', () => {
    expect(consentWordingFor('DK')).toEqual({
      region: 'DK',
      label: 'Danmark',
      language: 'da',
      text: 'Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.',
    });
    expect(consentWordingFor('DE').text).toBe(
      'Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Rechner. Ist das für alle in Ordnung?',
    );
    expect(consentWordingFor('FR').text).toBe(
      'J’enregistre cette réunion. L’enregistrement et le compte rendu restent sur ma machine.',
    );
  });

  test('any other country gets the English draft, labelled with its name', () => {
    const wording = consentWordingFor('SE');
    expect(wording.language).toBe('en');
    expect(wording.label).toBe('Sweden');
  });
});

describe('heard languages', () => {
  test('are named in their own language', () => {
    expect(languageAutonym('da')).toBe('Dansk');
    expect(languageAutonym('en')).toBe('English');
    expect(languageAutonym('de')).toBe('Deutsch');
    expect(languageAutonym('fr')).toBe('Français');
  });

  test('read as a list, and as nothing when none was heard', () => {
    expect(heardLanguagesLabel(['da', 'en'])).toBe('Dansk, English');
    expect(heardLanguagesLabel([])).toBe('');
  });
});
