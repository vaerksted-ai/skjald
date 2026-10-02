import { describe, expect, test } from 'bun:test';

import { HVISKE_MODEL, activeTier, speechTiers, tierLine, writerTiers } from '../../src/lib/modelTiers';

describe('speechTiers', () => {
  test('a phone steps up from the compact turbo to the compact large-v3, and stops there', () => {
    const t = speechTiers({ provider: 'localWhisper', model: 'large-v3-turbo-q5_0' }, true);
    expect(t.standard.model).toBe('large-v3-turbo-q5_0');
    expect(t.large?.model).toBe('large-v3-q5_0');
    expect(speechTiers({ provider: 'localWhisper', model: 'large-v3-q5_0' }, true).large).toBeNull();
  });

  test('a small phone gets the compact turbo as its Large', () => {
    expect(speechTiers({ provider: 'localWhisper', model: 'small-q5_1' }, true).large?.model).toBe('large-v3-turbo-q5_0');
  });

  test('a GPU desktop steps from large-v3-turbo to large-v3', () => {
    const t = speechTiers({ provider: 'localWhisper', model: 'large-v3-turbo' }, false);
    expect(t.large?.model).toBe('large-v3');
    expect(t.large?.sizeMb).toBe(2951);
  });

  test('Parakeet stays Standard where it is recommended; Large is compact Whisper', () => {
    const t = speechTiers({ provider: 'parakeet', model: 'parakeet-tdt-0.6b-v3-int8' }, false);
    expect(t.standard.provider).toBe('parakeet');
    expect(t.large?.model).toBe('large-v3-turbo-q5_0');
  });
});

describe('writerTiers', () => {
  test('Large is one step up the Gemma / Qwen ladder', () => {
    expect(writerTiers('gemma3:1b').large?.model).toBe('qwen3.5:2b');
    expect(writerTiers('qwen3.5:2b').large?.model).toBe('qwen3.5:4b');
  });

  test('the biggest recommended model has no Large', () => {
    expect(writerTiers('qwen3.5:4b').large).toBeNull();
  });

  test('a model off the ladder offers no Large', () => {
    expect(writerTiers('gemma3:4b').large).toBeNull();
  });
});

describe('activeTier', () => {
  const tiers = writerTiers('qwen3.5:2b');
  test('reads the stored model back as a tier', () => {
    expect(activeTier({ provider: 'builtin-ai', model: 'qwen3.5:2b' }, tiers)).toBe('standard');
    expect(activeTier({ provider: 'builtin-ai', model: 'qwen3.5:4b' }, tiers)).toBe('large');
  });
  test('a custom model selects neither', () => {
    expect(activeTier({ provider: 'builtin-ai', model: 'llama3:8b' }, tiers)).toBeNull();
    expect(activeTier(null, tiers)).toBeNull();
  });
  test('the same name from another provider selects neither', () => {
    expect(activeTier({ provider: 'ollama', model: 'qwen3.5:2b' }, tiers)).toBeNull();
    expect(activeTier({ model: 'qwen3.5:2b' }, tiers)).toBeNull();
  });
});

describe('tierLine', () => {
  const model = { provider: 'localWhisper' as const, model: 'large-v3-turbo-q5_0', name: 'x', sizeMb: 547 };
  test('says what state the tier is in', () => {
    expect(tierLine(model, { kind: 'ready' }, true)).toBe('547 MB · in use');
    expect(tierLine(model, { kind: 'ready' }, false)).toBe('547 MB · installed');
    expect(tierLine(model, { kind: 'downloading', progress: 41.6 }, false)).toBe('547 MB · Downloading 42%');
    expect(tierLine(model, { kind: 'missing' }, false)).toContain('Downloads when you choose it');
  });
});

describe('the Danish model', () => {
  test('is its own tier once offered, and only when it is the stored model', () => {
    const tiers = { ...speechTiers({ provider: 'localWhisper', model: 'small-q5_1' }, true), danish: HVISKE_MODEL };
    expect(activeTier({ provider: 'hviske', model: 'hviske-v5-tiny' }, tiers)).toBe('danish');
    expect(activeTier({ provider: 'localWhisper', model: 'small-q5_1' }, tiers)).toBe('standard');
    expect(activeTier({ provider: 'hviske', model: 'hviske-v5-tiny' }, speechTiers({ provider: 'localWhisper', model: 'small-q5_1' }, true))).toBeNull();
  });
});
