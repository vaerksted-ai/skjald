import { describe, expect, test } from 'bun:test';

import {
  builtinStatus,
  engineStatus,
  formatModelSize,
  modelRowSpec,
  modelsSummaryLine,
  outcomePrivacyNote,
  outcomeProvidersFor,
  outcomeRecipient,
  parakeetDisplayName,
  providerDescription,
  transcriptionModelName,
  whisperDisplayName,
  type ModelStatusInfo,
} from '../../src/components/settings/modelRows';

const AVAILABLE: ModelStatusInfo = { state: 'available', progress: 0, error: null };
const MISSING: ModelStatusInfo = { state: 'missing', progress: 0, error: null };

describe('status mapping', () => {
  test('Whisper and Parakeet statuses map to one state', () => {
    expect(engineStatus('Available').state).toBe('available');
    expect(engineStatus('Missing').state).toBe('missing');
    expect(engineStatus({ Downloading: { progress: 41.6 } })).toEqual({ state: 'downloading', progress: 41.6, error: null });
    expect(engineStatus({ Error: 'no space' })).toEqual({ state: 'error', progress: 0, error: 'no space' });
    expect(engineStatus({ Corrupted: { file_size: 1, expected_min_size: 2 } }).state).toBe('corrupted');
  });

  test('built-in statuses map too, taking live progress over the listed one', () => {
    expect(builtinStatus({ type: 'not_downloaded' }).state).toBe('missing');
    expect(builtinStatus({ type: 'available' }).state).toBe('available');
    expect(builtinStatus({ type: 'downloading', progress: 10 }, 55).progress).toBe(55);
    expect(builtinStatus({ type: 'downloading', progress: 10 }).progress).toBe(10);
    expect(builtinStatus({ type: 'error' }).state).toBe('error');
    expect(builtinStatus({ type: 'corrupted' }).state).toBe('corrupted');
  });
});

describe('formatModelSize', () => {
  test('writes the unit after a space, in GB from 1000 MB', () => {
    expect(formatModelSize(3100)).toBe('3.1 GB');
    expect(formatModelSize(600)).toBe('600 MB');
    expect(formatModelSize(487.6)).toBe('488 MB');
  });
});

describe('modelRowSpec', () => {
  test('the model in use reads "3.1 GB · in use" and can only be removed', () => {
    expect(modelRowSpec({ status: AVAILABLE, inUse: true, sizeLabel: '3.1 GB' })).toEqual({
      description: '3.1 GB · in use',
      problem: false,
      progress: null,
      actions: ['remove'],
    });
  });

  test('a downloaded model that is not in use can be used or removed', () => {
    const spec = modelRowSpec({ status: AVAILABLE, inUse: false, sizeLabel: '1.5 GB' });
    expect(spec.description).toBe('1.5 GB');
    expect(spec.actions).toEqual(['use', 'remove']);
  });

  test('what a model is good for shows unless it is in use', () => {
    expect(modelRowSpec({ status: AVAILABLE, inUse: false, sizeLabel: '1.5 GB', detail: 'Balanced quality' }).description).toBe(
      '1.5 GB · Balanced quality',
    );
    expect(modelRowSpec({ status: AVAILABLE, inUse: true, sizeLabel: '1.5 GB', detail: 'Balanced quality' }).description).toBe(
      '1.5 GB · in use',
    );
  });

  test('a recommended model says so until it is in use', () => {
    expect(modelRowSpec({ status: AVAILABLE, inUse: false, sizeLabel: '800 MB', recommended: true }).description).toBe(
      '800 MB · recommended',
    );
    expect(modelRowSpec({ status: AVAILABLE, inUse: true, sizeLabel: '800 MB', recommended: true }).description).toBe(
      '800 MB · in use',
    );
  });

  test('a model not downloaded shows its size and what it is for', () => {
    expect(
      modelRowSpec({ status: MISSING, inUse: false, sizeLabel: '600 MB', detail: 'English only, no language choice' }),
    ).toEqual({
      description: '600 MB · English only, no language choice',
      problem: false,
      progress: null,
      actions: ['download'],
    });
  });

  test('a download shows its percentage and a bar, and can be cancelled', () => {
    const spec = modelRowSpec({ status: { state: 'downloading', progress: 42.4, error: null }, inUse: false, sizeLabel: '600 MB' });
    expect(spec.description).toBe('Downloading · 42%');
    expect(spec.progress).toBe(42.4);
    expect(spec.actions).toEqual(['cancel']);
  });

  test('a download can say how far it is beyond the percentage', () => {
    const spec = modelRowSpec({
      status: { state: 'downloading', progress: 15, error: null },
      inUse: false,
      sizeLabel: '800 MB',
      progressNote: '120.0 of 800.0 MiB',
    });
    expect(spec.description).toBe('Downloading · 15% · 120.0 of 800.0 MiB');
  });

  test('a download the engine cannot stop offers no cancel', () => {
    const spec = modelRowSpec({
      status: { state: 'downloading', progress: 5, error: null },
      inUse: false,
      cancellable: false,
      sizeLabel: '800 MB',
    });
    expect(spec.actions).toEqual([]);
    expect(spec.progress).toBe(5);
  });

  test('a cancel in flight offers nothing', () => {
    const spec = modelRowSpec({
      status: { state: 'downloading', progress: 42, error: null },
      inUse: false,
      cancelling: true,
      sizeLabel: '600 MB',
    });
    expect(spec.description).toBe('Cancelling…');
    expect(spec.actions).toEqual([]);
  });

  test('errors and damaged files are problems with a way forward', () => {
    const failed = modelRowSpec({ status: { state: 'error', progress: 0, error: 'timeout' }, inUse: false, sizeLabel: '600 MB' });
    expect(failed).toMatchObject({ description: 'The download failed. timeout', problem: true, actions: ['retry'] });
    const damaged = modelRowSpec({ status: { state: 'corrupted', progress: 0, error: null }, inUse: false, sizeLabel: '600 MB' });
    expect(damaged).toMatchObject({ problem: true, actions: ['remove', 'redownload'] });
  });
});

describe('model names', () => {
  test('Whisper names read as the models are known', () => {
    expect(whisperDisplayName('large-v3-turbo')).toBe('Whisper Large V3 Turbo');
    expect(whisperDisplayName('medium-q5_0')).toBe('Whisper Medium');
    expect(whisperDisplayName('base')).toBe('Whisper base');
  });

  test('Parakeet takes its friendly name', () => {
    expect(parakeetDisplayName('parakeet-tdt-0.6b-v3-int8')).toBe('Parakeet Lightning');
  });

  test('the saved transcription config is named by its engine, or empty', () => {
    expect(transcriptionModelName('localWhisper', 'small')).toBe('Whisper Small');
    expect(transcriptionModelName('parakeet', 'parakeet-tdt-0.6b-v3-int8')).toBe('Parakeet Lightning');
    expect(transcriptionModelName('localWhisper', '')).toBe('');
  });
});

describe('outcome providers', () => {
  test('an iPhone and an iPad offer only the built-in model', () => {
    expect(outcomeProvidersFor('iphone')).toEqual(['builtin-ai']);
    expect(outcomeProvidersFor('ipad')).toEqual(['builtin-ai']);
  });

  test('a computer offers the built-in model, Ollama and the cloud providers', () => {
    expect(outcomeProvidersFor('mac')).toEqual(['builtin-ai', 'ollama', 'claude', 'groq', 'openai', 'openrouter']);
    expect(outcomeProvidersFor('other')).toEqual(outcomeProvidersFor('mac'));
  });

  test('describes where each one runs', () => {
    expect(providerDescription('builtin-ai', 'iPhone')).toBe('Runs inside Skjald, on this iPhone.');
    expect(providerDescription('claude', 'Mac')).toBe('Runs at Claude, with your own key.');
  });
});

describe('outcomeRecipient', () => {
  test('the built-in model and a local Ollama keep the transcript here', () => {
    expect(outcomeRecipient({ provider: 'builtin-ai' })).toBeNull();
    expect(outcomeRecipient({ provider: 'ollama' })).toBeNull();
    expect(outcomeRecipient({ provider: 'ollama', ollamaEndpoint: 'http://localhost:11434' })).toBeNull();
    expect(outcomeRecipient({ provider: 'ollama', ollamaEndpoint: 'http://127.0.0.1:11434' })).toBeNull();
  });

  test('Ollama pointed at another machine sends there', () => {
    expect(outcomeRecipient({ provider: 'ollama', ollamaEndpoint: 'http://gpu-box.lan:11434' })).toBe('gpu-box.lan');
  });

  test('every cloud provider is named', () => {
    expect(outcomeRecipient({ provider: 'claude' })).toBe('Claude (Anthropic)');
    expect(outcomeRecipient({ provider: 'groq' })).toBe('Groq');
    expect(outcomeRecipient({ provider: 'openai' })).toBe('OpenAI');
    expect(outcomeRecipient({ provider: 'openrouter' })).toBe('OpenRouter');
  });

  test('a custom endpoint sends to its host unless it is this machine', () => {
    expect(outcomeRecipient({ provider: 'custom-openai', customOpenAIEndpoint: 'https://llm.example.com/v1' })).toBe(
      'llm.example.com',
    );
    expect(outcomeRecipient({ provider: 'custom-openai', customOpenAIEndpoint: 'http://localhost:8000/v1' })).toBeNull();
    expect(outcomeRecipient({ provider: 'custom-openai', customOpenAIEndpoint: '' })).toBeNull();
  });

  test('the note names the recipient and says the recording stays', () => {
    expect(outcomePrivacyNote('OpenAI', 'Mac')).toBe(
      'Outcomes and Ask send the transcript text to OpenAI. The recording stays on this Mac.',
    );
    expect(outcomePrivacyNote(null, 'Mac')).toBeNull();
  });
});

describe('modelsSummaryLine', () => {
  test('lists the models and the device', () => {
    expect(
      modelsSummaryLine({
        transcription: 'Whisper Large V3',
        outcomeModel: 'gemma3:1b',
        outcomeProvider: 'builtin-ai',
        recipient: null,
        deviceName: 'Mac',
      }),
    ).toBe('Whisper Large V3 · gemma3:1b · on this Mac');
  });

  test('says so when the outcome model is a cloud one', () => {
    expect(
      modelsSummaryLine({
        transcription: 'Whisper Large V3',
        outcomeModel: 'gpt-4o',
        outcomeProvider: 'openai',
        recipient: 'OpenAI',
        deviceName: 'Mac',
      }),
    ).toBe('Whisper Large V3 · gpt-4o · transcription on this Mac');
  });

  test('leaves out a model that is not chosen yet', () => {
    expect(
      modelsSummaryLine({
        transcription: '',
        outcomeModel: '',
        outcomeProvider: 'builtin-ai',
        recipient: null,
        deviceName: 'iPhone',
      }),
    ).toBe('on this iPhone');
  });
});
