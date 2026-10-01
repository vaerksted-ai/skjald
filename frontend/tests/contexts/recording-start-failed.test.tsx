import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';

// Bun shares module mocks between test files; restore the Tauri modules after this suite.
const originalEvent = { ...await import('@tauri-apps/api/event') };
const originalCore = { ...await import('@tauri-apps/api/core') };
const originalNavigation = { ...await import('next/navigation') };
afterAll(() => {
  mock.module('@tauri-apps/api/event', () => originalEvent);
  mock.module('@tauri-apps/api/core', () => originalCore);
  mock.module('next/navigation', () => originalNavigation);
});

// The provider's "transcription running behind" toast links to the model settings, which needs
// the App Router; there is none in a bare renderer.
mock.module('next/navigation', () => ({ useRouter: () => ({ push: () => {} }) }));

const handlers = new Map<string, (event: { payload?: unknown }) => void>();
mock.module('@tauri-apps/api/event', () => ({
  listen: async (name: string, callback: (event: { payload?: unknown }) => void) => {
    handlers.set(name, callback);
    return () => handlers.delete(name);
  },
}));
mock.module('@tauri-apps/api/core', () => ({
  invoke: async (command: string) => {
    if (command === 'get_recording_state') {
      return { is_recording: false, is_paused: false, is_active: false, recording_duration: null, active_duration: null };
    }
    return null;
  },
}));

const { RecordingStateProvider, RecordingStatus, useRecordingState } = await import('../../src/contexts/RecordingStateContext');

let context: ReturnType<typeof useRecordingState>;
function Probe() {
  context = useRecordingState();
  return null;
}

const emit = (name: string, payload?: unknown) => act(async () => { handlers.get(name)?.({ payload }); });

let renderer: ReactTestRenderer;
const realSetInterval = globalThis.setInterval;
const realClearInterval = globalThis.clearInterval;
beforeEach(async () => {
  handlers.clear();
  // recording-started begins 500ms state polling; keep it from running during the suite.
  globalThis.setInterval = (() => 1) as unknown as typeof setInterval;
  globalThis.clearInterval = (() => {}) as typeof clearInterval;
  await act(async () => {
    renderer = create(<RecordingStateProvider><Probe /></RecordingStateProvider>);
  });
});
afterEach(async () => {
  await act(async () => renderer.unmount());
  globalThis.setInterval = realSetInterval;
  globalThis.clearInterval = realClearInterval;
});

describe('a start that Rust began and could not finish', () => {
  test('leaves STARTING and reports the failure instead of latching', async () => {
    await emit('recording-starting');
    expect(context.isStartingRecording).toBe(true);

    await emit('recording-start-failed', { message: 'Microphone verification failed' });
    expect(context.isStartingRecording).toBe(false);
    expect(context.status).toBe(RecordingStatus.ERROR);
    expect(context.statusMessage).toBe('Microphone verification failed');
  });

  test('falls back to a generic message when the event carries none', async () => {
    await emit('recording-starting');
    await emit('recording-start-failed');
    expect(context.status).toBe(RecordingStatus.ERROR);
    expect(context.statusMessage).toBe('Recording failed to start');
  });

  test('never overrides a recording that is already live', async () => {
    await emit('recording-starting');
    await emit('recording-started');
    expect(context.status).toBe(RecordingStatus.RECORDING);

    await emit('recording-start-failed', { message: 'late and stale' });
    expect(context.status).toBe(RecordingStatus.RECORDING);
  });

  test('is ignored when no start was in progress', async () => {
    await emit('recording-start-failed', { message: 'stray' });
    expect(context.status).toBe(RecordingStatus.IDLE);
  });
});
