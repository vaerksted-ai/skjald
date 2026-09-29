import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

const originalCore = { ...await import('@tauri-apps/api/core') };
const originalEvent = { ...await import('@tauri-apps/api/event') };
afterAll(() => {
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('@tauri-apps/api/event', () => originalEvent);
});

// Bun has no DOM; ConfigProvider reads localStorage on mount.
const localStore = new Map<string, string>();
globalThis.localStorage = {
  getItem: (key: string) => localStore.get(key) ?? null,
  setItem: (key: string, value: string) => { localStore.set(key, value); },
  removeItem: (key: string) => { localStore.delete(key); },
  key: (index: number) => [...localStore.keys()][index] ?? null,
  get length() { return localStore.size; },
  clear: () => localStore.clear(),
} as Storage;

type Deferred<T> = { promise: Promise<T>; resolve: (value: T) => void; reject: (error: unknown) => void };
function deferred<T>(): Deferred<T> {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

let transcriptConfig: Deferred<unknown>;
let devicePreferences: Deferred<unknown>;
mock.module('@tauri-apps/api/core', () => ({
  invoke: async (command: string) => {
    if (command === 'api_get_transcript_config') return transcriptConfig.promise;
    if (command === 'get_recording_preferences') return devicePreferences.promise;
    if (command === 'get_ollama_models') return [];
    return null;
  },
}));
mock.module('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));

const { ConfigProvider, useConfig } = await import('../../src/contexts/ConfigContext');

let config: ReturnType<typeof useConfig>;
function Probe() {
  config = useConfig();
  return null;
}

let renderer: ReactTestRenderer;
beforeEach(async () => {
  localStore.clear();
  transcriptConfig = deferred();
  devicePreferences = deferred();
  await act(async () => {
    renderer = create(<ConfigProvider><Probe /></ConfigProvider>);
  });
});
afterEach(async () => {
  await act(async () => renderer.unmount());
});

describe('recording config is only "loaded" once both saved values have been read', () => {
  test('starts as defaults and not loaded', () => {
    expect(config.isRecordingConfigLoaded).toBe(false);
    expect(config.transcriptModelConfig.provider).toBe('parakeet');
    expect(config.selectedDevices.micDevice).toBeNull();
  });

  test('stays not loaded until the devices are read too', async () => {
    await act(async () => { transcriptConfig.resolve({ provider: 'localWhisper', model: 'large-v3', apiKey: null }); });
    expect(config.transcriptModelConfig.provider).toBe('localWhisper');
    expect(config.isRecordingConfigLoaded).toBe(false);

    await act(async () => { devicePreferences.resolve({ preferred_mic_device: 'USB Mic', preferred_system_device: null }); });
    expect(config.isRecordingConfigLoaded).toBe(true);
    expect(config.selectedDevices.micDevice).toBe('USB Mic');
  });

  test('stays not loaded until the provider is read too', async () => {
    await act(async () => { devicePreferences.resolve({ preferred_mic_device: 'USB Mic', preferred_system_device: null }); });
    expect(config.isRecordingConfigLoaded).toBe(false);

    await act(async () => { transcriptConfig.resolve({ provider: 'localWhisper', model: 'large-v3', apiKey: null }); });
    expect(config.isRecordingConfigLoaded).toBe(true);
  });

  test('a failed read still settles, so an unreadable config cannot block a start forever', async () => {
    await act(async () => {
      transcriptConfig.reject(new Error('db locked'));
      devicePreferences.reject(new Error('db locked'));
    });
    expect(config.isRecordingConfigLoaded).toBe(true);
    expect(config.transcriptModelConfig.provider).toBe('parakeet');
  });

  test('saved values that equal the defaults still flip the flag (nothing else changes)', async () => {
    await act(async () => {
      transcriptConfig.resolve({ provider: 'parakeet', model: 'parakeet-tdt-0.6b-v3-int8', apiKey: null });
      devicePreferences.resolve(null);
    });
    expect(config.isRecordingConfigLoaded).toBe(true);
  });
});
