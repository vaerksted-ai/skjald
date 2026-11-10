import { describe, expect, test } from 'bun:test';

import { announcedText, cloudSendFor, consentWordingFor, HIDE_REGION_TEXT_FOR_CLOUD } from '../../src/lib/consentWording';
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

const AUDIO_LINE =
  'I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.';
const TEXT_LINE =
  'I’m recording this meeting. If I send it to Skjald Cloud, the transcript text (not the audio) is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.';

describe('consentWordingFor, a Cloud meeting', () => {
  const regions = ['DK', 'DE', 'FR', 'SE'];

  test('a device meeting is exactly today’s wording in every region', () => {
    for (const region of regions) {
      expect(consentWordingFor(region, null)).toEqual(consentWordingFor(region));
      expect(consentWordingFor(region).cloudLine).toBeUndefined();
    }
  });

  test('the region sentence is hidden for a Cloud meeting by default (CPO ruling, 2026-11-01)', () => {
    expect(HIDE_REGION_TEXT_FOR_CLOUD).toBe(true);
  });

  test('shows the English line alone: the region text is dropped, the label stays, the language is English', () => {
    for (const region of regions) {
      const device = consentWordingFor(region);
      expect(consentWordingFor(region, 'audio')).toEqual({ ...device, text: '', language: 'en', cloudLine: AUDIO_LINE });
      expect(consentWordingFor(region, 'text')).toEqual({ ...device, text: '', language: 'en', cloudLine: TEXT_LINE });
    }
  });

  test('the consent record keeps what was shown: the English line for Cloud, today’s text for a device meeting', () => {
    expect(announcedText(consentWordingFor('DK'))).toBe(consentWordingFor('DK').text);
    expect(announcedText(consentWordingFor('DK', 'audio'))).toBe(AUDIO_LINE);
    expect(announcedText(consentWordingFor('DE', 'audio'))).toBe(AUDIO_LINE);
    expect(announcedText(consentWordingFor('FR', 'text'))).toBe(TEXT_LINE);
    expect(announcedText(consentWordingFor('SE', 'text'))).toBe(TEXT_LINE);
  });
});

describe('cloudSendFor', () => {
  test('Cloud and Cloud only upload the audio', () => {
    expect(cloudSendFor({ chosen: 'cloud', available: true })).toBe('audio');
    expect(cloudSendFor({ chosen: 'cloud_only', available: true })).toBe('audio');
  });

  test('Ask each time sends the text of what was transcribed here', () => {
    expect(cloudSendFor({ chosen: 'ask', available: true })).toBe('text');
  });

  test('on the device, or with Cloud not connected, nothing is sent', () => {
    expect(cloudSendFor({ chosen: 'device', available: true })).toBeNull();
    expect(cloudSendFor({ chosen: 'device', available: false })).toBeNull();
    expect(cloudSendFor({ chosen: 'cloud', available: false })).toBeNull();
    expect(cloudSendFor({ chosen: 'ask', available: false })).toBeNull();
  });

  test('Cloud only still waits for Cloud when it is not connected, so the line stays', () => {
    expect(cloudSendFor({ chosen: 'cloud_only', available: false })).toBe('audio');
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
