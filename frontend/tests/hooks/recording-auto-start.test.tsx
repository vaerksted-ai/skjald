import { beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create } from 'react-test-renderer';

// The tray starts a recording by reloading the app with a sessionStorage flag, so the hook
// mounts before ConfigContext has read the saved provider and devices.
const { RecordingStatus } = await import('../../src/contexts/RecordingStateContext');

const store = new Map<string, string>();
(globalThis as Record<string, unknown>).sessionStorage = {
  getItem: (key: string) => store.get(key) ?? null,
  setItem: (key: string, value: string) => { store.set(key, value); },
  removeItem: (key: string) => { store.delete(key); },
};
(globalThis as Record<string, unknown>).window = { addEventListener() {}, removeEventListener() {}, dispatchEvent: () => true };

type ConfigState = {
  selectedDevices: { micDevice: string | null; systemDevice: string | null };
  transcriptModelConfig: { provider: string; model: string; apiKey: string | null };
  isRecordingConfigLoaded: boolean;
};
const defaults: ConfigState = {
  selectedDevices: { micDevice: null, systemDevice: null },
  transcriptModelConfig: { provider: 'parakeet', model: 'parakeet-tdt-0.6b-v3-int8', apiKey: null },
  isRecordingConfigLoaded: false,
};
let configState: ConfigState = defaults;

// A machine that only has a Whisper model installed.
const invoke = mock(async (command: string) => {
  if (command === 'whisper_init' || command === 'parakeet_init') return null;
  if (command === 'whisper_has_available_models') return true;
  if (command === 'parakeet_has_available_models') return false;
  if (command.endsWith('_get_available_models')) return [];
  throw new Error(`Unexpected command: ${command}`);
});
const startRecordingWithDevices = mock(async (..._args: unknown[]) => 'started');
const setStatus = mock((..._args: unknown[]) => {});
const notify = mock(() => {});

mock.module('@tauri-apps/api/core', () => ({ invoke }));
mock.module('sonner', () => ({ toast: { info: notify, error: notify, success: notify, warning: notify } }));
// Stable objects, as the real providers return: fresh functions per render would re-run the
// auto-start effect on their own (they are its dependencies) and hide a missing one.
const transcriptsApi = { clearTranscripts() {}, setMeetingTitle() {} };
const sidebarApi = { setIsMeetingActive() {} };
mock.module('../../src/contexts/TranscriptContext', () => ({ useTranscripts: () => transcriptsApi }));
mock.module('../../src/components/Sidebar/SidebarProvider', () => ({ useSidebar: () => sidebarApi }));
mock.module('../../src/contexts/ConfigContext', () => ({ useConfig: () => configState }));
mock.module('../../src/contexts/RecordingStateContext', () => ({
  RecordingStatus,
  useRecordingState: () => ({ setStatus }),
}));
mock.module('../../src/services/recordingService', () => ({ recordingService: { startRecordingWithDevices } }));
mock.module('../../src/lib/analytics', () => ({ default: new Proxy({}, { get: () => () => {} }) }));
mock.module('../../src/lib/recordingNotification', () => ({ showRecordingNotification: async () => {} }));

const { useRecordingStart } = await import('../../src/hooks/useRecordingStart');

const showModal = mock((..._args: unknown[]) => {});
// Stable, like the state setter the home page passes.
const setIsRecording = () => {};
function Probe() {
  useRecordingStart(false, setIsRecording, showModal);
  return null;
}
const render = () => <Probe />;

beforeEach(() => {
  store.clear();
  configState = defaults;
  for (const fn of [invoke, startRecordingWithDevices, setStatus, notify, showModal]) fn.mockClear();
});

describe('starting a recording from the tray (auto-start flag)', () => {
  test('waits for the saved config instead of judging readiness against the defaults', async () => {
    store.set('autoStartRecording', 'true');
    let renderer!: ReturnType<typeof create>;
    await act(async () => { renderer = create(render()); });

    expect(startRecordingWithDevices).not.toHaveBeenCalled();
    expect(showModal).not.toHaveBeenCalled(); // not "model not ready" for the default Parakeet
    expect(invoke).not.toHaveBeenCalled();
    expect(store.get('autoStartRecording')).toBe('true'); // kept for when config arrives

    await act(async () => {
      configState = {
        selectedDevices: { micDevice: 'USB Mic', systemDevice: 'BlackHole 2ch' },
        transcriptModelConfig: { provider: 'localWhisper', model: 'large-v3-turbo', apiKey: null },
        isRecordingConfigLoaded: true,
      };
      renderer.update(render());
    });

    expect(showModal).not.toHaveBeenCalled();
    expect(startRecordingWithDevices).toHaveBeenCalledTimes(1);
    expect(startRecordingWithDevices.mock.calls[0]!.slice(0, 2)).toEqual(['USB Mic', 'BlackHole 2ch']);
    expect(store.has('autoStartRecording')).toBe(false);
    await act(async () => renderer.unmount());
  });

  test('checks the provider that was actually saved (Whisper), not Parakeet', async () => {
    store.set('autoStartRecording', 'true');
    configState = { ...defaults, transcriptModelConfig: { provider: 'localWhisper', model: 'large-v3-turbo', apiKey: null }, isRecordingConfigLoaded: true };
    let renderer!: ReturnType<typeof create>;
    await act(async () => { renderer = create(render()); });

    const commands = invoke.mock.calls.map(call => call[0]);
    expect(commands).toContain('whisper_has_available_models');
    expect(commands).not.toContain('parakeet_has_available_models');
    await act(async () => renderer.unmount());
  });

  test('starts even when the saved values equal the defaults (the flag alone must re-trigger it)', async () => {
    store.set('autoStartRecording', 'true');
    configState = { ...defaults, transcriptModelConfig: { ...defaults.transcriptModelConfig }, isRecordingConfigLoaded: false };
    invoke.mockImplementation(async (command: string) => command === 'parakeet_has_available_models' ? true : null);
    let renderer!: ReturnType<typeof create>;
    await act(async () => { renderer = create(render()); });
    expect(startRecordingWithDevices).not.toHaveBeenCalled();

    await act(async () => {
      configState = { ...configState, isRecordingConfigLoaded: true }; // nothing else changes
      renderer.update(render());
    });
    expect(startRecordingWithDevices).toHaveBeenCalledTimes(1);
    await act(async () => renderer.unmount());
  });

  test('still refuses, with the model setup prompt, when the saved provider has no model', async () => {
    store.set('autoStartRecording', 'true');
    invoke.mockImplementation(async (command: string) => command.endsWith('_get_available_models') ? [] : command.endsWith('_has_available_models') ? false : null);
    configState = { ...defaults, transcriptModelConfig: { provider: 'localWhisper', model: 'large-v3-turbo', apiKey: null }, isRecordingConfigLoaded: true };
    let renderer!: ReturnType<typeof create>;
    await act(async () => { renderer = create(render()); });

    expect(startRecordingWithDevices).not.toHaveBeenCalled();
    expect(showModal).toHaveBeenCalledTimes(1);
    expect(store.has('autoStartRecording')).toBe(false);
    await act(async () => renderer.unmount());
  });

  test('does nothing without the flag, loaded or not', async () => {
    configState = { ...defaults, isRecordingConfigLoaded: true };
    let renderer!: ReturnType<typeof create>;
    await act(async () => { renderer = create(render()); });
    expect(startRecordingWithDevices).not.toHaveBeenCalled();
    await act(async () => renderer.unmount());
  });
});
