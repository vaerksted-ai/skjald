import { describe, expect, test } from 'bun:test';

import { engineForLanguage, engineLabel } from '../../src/lib/reprocessEngine';

describe('engineForLanguage', () => {
  test('Danish goes to hviske when it is installed, even if Parakeet is the set-up engine', () => {
    const e = engineForLanguage('da', 'parakeet', true);
    expect(e.provider).toBe('hviske');
    expect(e.language).toBeNull();
    expect(e.note).toBeNull();
  });

  test('Danish without hviske stays with the configured engine and says what is missing', () => {
    const e = engineForLanguage('da', 'parakeet', false);
    expect(e.provider).toBe('parakeet');
    expect(e.note).toContain('not installed');
    const w = engineForLanguage('da', 'localWhisper', false);
    expect(w.provider).toBe('localWhisper');
    expect(w.language).toBe('da');
  });

  test('another language is passed to Whisper, and Parakeet is left to listen for itself', () => {
    expect(engineForLanguage('de', 'localWhisper', true)).toMatchObject({ provider: 'localWhisper', language: 'de', note: null });
    expect(engineForLanguage('de', 'parakeet', true)).toMatchObject({ provider: 'parakeet', language: null, note: null });
  });

  test('hviske as the set-up engine cannot hear another language, so Whisper takes it', () => {
    const e = engineForLanguage('sv', 'hviske', true);
    expect(e.provider).toBe('localWhisper');
    expect(e.language).toBe('sv');
    expect(e.note).toContain('only hears Danish');
  });

  test('automatic keeps the configured engine and sends no language', () => {
    expect(engineForLanguage('auto', 'localWhisper', true)).toMatchObject({ provider: 'localWhisper', language: null });
    expect(engineForLanguage('auto', 'hviske', true)).toMatchObject({ provider: 'hviske', language: null, note: null });
  });

  test('labels name the engine plainly', () => {
    expect(engineLabel('hviske')).toBe('hviske (Danish)');
    expect(engineLabel('localWhisper')).toBe('Whisper');
    expect(engineLabel(null)).toBe('the current engine');
  });
});
