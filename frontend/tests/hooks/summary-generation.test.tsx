import { afterAll, afterEach, beforeEach, describe, expect, mock, test } from 'bun:test';
import { useEffect, useState } from 'react';
import { act, create, type ReactTestRenderer } from 'react-test-renderer';
import { parseSummaryContent } from '../../src/lib/summary-content';
import { rememberInsertBelow, wasInsertBelow } from '../../src/lib/summary-generation-mode';
import type { MeetingSummary, SummaryProcessResponse } from '../../src/types';

// Bun shares module mocks between test files; restore application modules after this suite.
const originalAnalytics = { ...await import('../../src/lib/analytics') };
const originalPreferences = { ...await import('../../src/lib/summary-language-preferences') };
const originalToast = { ...await import('sonner') };
afterAll(() => {
  mock.module('../../src/lib/analytics', () => originalAnalytics);
  mock.module('../../src/lib/summary-language-preferences', () => originalPreferences);
  mock.module('sonner', () => originalToast);
});

mock.module('next/navigation', () => ({ usePathname: () => '/meeting-details', useRouter: () => ({}) }));
mock.module('../../src/contexts/RecordingStateContext', () => ({ useRecordingState: () => ({ isRecording: false }) }));
const notify = mock(() => {});
mock.module('sonner', () => ({ toast: { info: notify, error: notify, success: notify, warning: notify } }));
const trackCompletion = mock(async (..._args: Parameters<typeof originalAnalytics.default.trackSummaryGenerationCompleted>) => {});
mock.module('../../src/lib/analytics', () => ({ default: {
  trackBackendConnection() {}, trackSummaryGenerationStarted: async () => {},
  trackSummaryGenerationCompleted: trackCompletion,
} }));
let startProcess: () => Promise<{ process_id: string }>;
let getSummary: (meetingId: string) => Promise<SummaryProcessResponse>;
const invoke = mock(async (command: string, args?: Record<string, unknown>): Promise<unknown> => {
  if (command === 'api_get_meetings') return [];
  if (command === 'api_get_summary') return getSummary(args!.meetingId as string);
  if (command === 'api_get_meeting_transcripts') return { transcripts: [{ text: 'Meeting transcript', timestamp: '00:00' }], total_count: 1 };
  if (command === 'get_ollama_models') return [{ name: 'test' }];
  if (command === 'api_process_transcript') return startProcess();
  if (command === 'api_cancel_summary') return { cancelled: true };
  throw new Error(`Unexpected command: ${command}`);
});
mock.module('@tauri-apps/api/core', () => ({ invoke }));
mock.module('../../src/lib/summary-language-preferences', () => ({
  readCachedDetectedSummaryLanguage: async () => null,
  detectAndCacheSummaryLanguage: async () => ({ language: 'en' }),
  readMeetingSummaryLanguage: async () => ({ language: 'en', storage: 'metadata' }),
}));
const { SidebarProvider, useSidebar } = await import('../../src/components/Sidebar/SidebarProvider');
const { useSummaryGeneration } = await import('../../src/hooks/meeting-details/useSummaryGeneration');

const response = (overrides: Partial<SummaryProcessResponse> = {}): SummaryProcessResponse => ({
  meeting_id: 'meeting-a', status: 'pending', start: 'attempt-a', end: null,
  data: null, error: null, meetingName: 'Meeting A', ...overrides,
});
let configuredModel = 'test';
let notesGetter: () => Promise<string | undefined> = async () => undefined;
const persistSummary = mock(async (_summary: MeetingSummary) => {});
// Bun has no DOM; the insert-below memory needs a localStorage.
const localStore = new Map<string, string>();
globalThis.localStorage = {
  getItem: (key: string) => localStore.get(key) ?? null,
  setItem: (key: string, value: string) => { localStore.set(key, value); },
  removeItem: (key: string) => { localStore.delete(key); },
  key: (index: number) => [...localStore.keys()][index] ?? null,
  get length() { return localStore.size; },
  clear: () => localStore.clear(),
} as Storage;
let state: ReturnType<typeof useSummaryGeneration>;
function Status({ initialSummary, meetingId = 'meeting-a' }: {
  initialSummary: SummaryProcessResponse; meetingId?: string;
}) {
  const [summary, setAiSummary] = useState<MeetingSummary | null>(() => parseSummaryContent(initialSummary.data));
  const [title, updateMeetingTitle] = useState('Original title');
  state = useSummaryGeneration({
    meeting: { id: meetingId, created_at: '2026-09-01T00:00:00Z' },
    transcripts: [], modelConfig: { provider: 'ollama', model: configuredModel, whisperModel: 'base' },
    isModelConfigLoading: false, selectedTemplate: 'daily_standup',
    setAiSummary, updateMeetingTitle, initialSummary,
    getCurrentNotesMarkdown: () => notesGetter(),
    onPersistSummary: persistSummary,
  });
  return <output>{state.summaryStatus}:{state.summaryError}:{title}:{JSON.stringify(summary)}</output>;
}

let renderer: ReactTestRenderer;
const timers = new Map<number, () => Promise<void>>();
let nextTimer = 0;
const realSetInterval = globalThis.setInterval;
const realClearInterval = globalThis.clearInterval;
beforeEach(() => {
  renderer = undefined as unknown as ReactTestRenderer;
  configuredModel = 'test';
  notesGetter = async () => undefined;
  persistSummary.mockReset();
  persistSummary.mockImplementation(async () => {});
  localStore.clear();
  timers.clear(); notify.mockClear(); trackCompletion.mockClear(); invoke.mockClear();
  getSummary = async () => response();
  startProcess = async () => ({ process_id: 'attempt-a' });
  globalThis.setInterval = ((callback: () => Promise<void>) => {
    const id = ++nextTimer; timers.set(id, callback); return id;
  }) as typeof setInterval;
  globalThis.clearInterval = ((id: number) => { timers.delete(id); }) as typeof clearInterval;
});
afterEach(async () => {
  if (renderer) await act(async () => renderer.unmount());
  globalThis.setInterval = realSetInterval;
  globalThis.clearInterval = realClearInterval;
});
async function show(initialSummary: SummaryProcessResponse | null, meetingId = 'meeting-a') {
  await act(async () => {
    const view = <SidebarProvider>{initialSummary && <Status key={meetingId} initialSummary={initialSummary} meetingId={meetingId} />}</SidebarProvider>;
    if (renderer) renderer.update(view); else renderer = create(view);
  });
}
const text = () => JSON.stringify(renderer.toJSON());
async function tick() {
  await act(async () => { for (const callback of [...timers.values()]) callback(); });
}

describe('summary state restored when returning to a meeting', () => {
  test('repeated recovery read failures end regeneration and retain visible notes', async () => {
    await show(response({ data: { markdown: 'Previous summary' } }));
    getSummary = async () => { throw new Error('Database unavailable'); };
    await tick();
    expect(state.summaryStatus).toBe('error');
    expect(state.summaryError).toContain('Database unavailable');
    expect(text()).toContain('Previous summary');
    expect(timers.size).toBe(0);
  });

  test('failed cancellation recovery ends loading without discarding visible notes', async () => {
    await show(response({ data: { markdown: 'Previous summary' } }));
    let reads = 0;
    getSummary = async () => {
      if (++reads === 1) return response({ status: 'cancelled' });
      throw new Error('Database unavailable');
    };
    await tick();
    expect(state.summaryStatus).toBe('error');
    expect(text()).toContain('Previous summary');
    expect(timers.size).toBe(0);
  });

  test.each(['read', 'callback'])('polling stops when %s fails and its error callback also rejects', async (failure) => {
    function RejectingConsumer() {
      const { startSummaryPolling } = useSidebar();
      useEffect(() => {
        startSummaryPolling('meeting-a', 'attempt-a', async () => {
          throw new Error('Consumer failed');
        });
      }, [startSummaryPolling]);
      return null;
    }
    await act(async () => {
      renderer = create(<SidebarProvider><RejectingConsumer /></SidebarProvider>);
    });
    getSummary = async () => {
      if (failure === 'read') throw new Error('Database unavailable');
      return response({ status: 'completed', data: { markdown: 'Finished summary' } });
    };
    await tick();
    expect(timers.size).toBe(0);
  });

  test('resumes pending generation after leaving and returning, then displays completion', async () => {
    await show(response());
    expect(text()).toContain('processing');
    await show(null);
    expect(timers.size).toBe(0);
    await show(response());
    expect(text()).toContain('processing');
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Finished summary' }, meetingName: 'New title' });
    await tick();
    expect(text()).toContain('completed');
    expect(text()).toContain('Finished summary');
    expect(text()).toContain('New title');
    expect(timers.size).toBe(0);
  });

  test('keeps regeneration loading with old content and restores content on failure', async () => {
    await show(response({ data: { markdown: 'Previous summary' } }));
    expect(text()).toContain('processing');
    getSummary = async () => response({ status: 'failed', error: 'Model unavailable', data: { markdown: 'Previous summary' } });
    await tick();
    expect(text()).toContain('completed');
    expect(text()).toContain('Previous summary');
  });

  test('shows a failure that happened while the meeting was closed', async () => {
    await show(response({ status: 'failed', error: 'Model unavailable' }));
    expect(text()).toContain('error');
    expect(text()).toContain('Model unavailable');
    expect(timers.size).toBe(0);
  });

  test('keeps restored notes and exposes a regeneration failure that happened while away', async () => {
    await show(response({ status: 'failed', error: 'Model unavailable', data: { markdown: 'Previous summary' } }));
    expect(state.summaryStatus).toBe('error');
    expect(text()).toContain('Model unavailable');
    expect(text()).toContain('Previous summary');
    expect(notify).not.toHaveBeenCalled();
  });

  test('ordinary rerenders keep the existing poll attached', async () => {
    const initial = response();
    await show(initial);
    const timer = [...timers.keys()][0];
    await show(initial);
    expect([...timers.keys()]).toEqual([timer]);
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Finished summary' } });
    await tick();
    expect(state.summaryStatus).toBe('completed');
  });

  test('hydrates completed and cancelled records without replaying notifications or analytics', async () => {
    await show(response({ status: 'completed', data: { markdown: 'Finished while away' } }));
    expect(state.summaryStatus).toBe('completed');
    expect(text()).toContain('Finished while away');
    await show(null);
    await show(response({ status: 'cancelled', data: { markdown: 'Restored summary' } }));
    expect(state.summaryStatus).toBe('completed');
    expect(text()).toContain('Restored summary');
    expect(timers.size).toBe(0);
    expect(notify).not.toHaveBeenCalled();
    expect(trackCompletion).not.toHaveBeenCalled();
  });

  test('ignores a response belonging to another meeting', async () => {
    await show(response({ meeting_id: 'meeting-b' }));
    expect(state.summaryStatus).toBe('idle');
    expect(timers.size).toBe(0);
  });

  test('Stop uses the restored process token', async () => {
    await show(response());
    await act(async () => state.handleStopGeneration());
    expect(invoke.mock.calls).toContainEqual(['api_cancel_summary', { meetingId: 'meeting-a', processId: 'attempt-a' }]);
    expect(state.summaryStatus).toBe('idle');
    expect(timers.size).toBe(0);
  });

  test('a late completion from meeting A cannot change meeting B', async () => {
    let resolve!: (value: SummaryProcessResponse) => void;
    getSummary = () => new Promise(done => { resolve = done; });
    await show(response());
    await tick();
    await show(response({ meeting_id: 'meeting-b', status: 'idle', start: null }), 'meeting-b');
    await act(async () => resolve(response({ status: 'completed', data: { markdown: 'Wrong meeting' } })));
    expect(state.summaryStatus).toBe('idle');
    expect(text()).not.toContain('Wrong meeting');
    expect(notify).not.toHaveBeenCalled();
  });

  test('leaving before the start response arrives keeps the backend job running for a later visit', async () => {
    let resolve!: (value: { process_id: string }) => void;
    startProcess = () => new Promise(done => { resolve = done; });
    await show(response({ status: 'idle', start: null }));
    let generation!: Promise<void>;
    await act(async () => { generation = state.handleGenerateSummary(); });
    await show(null);
    await act(async () => { resolve({ process_id: 'attempt-a' }); await generation; });
    expect(invoke.mock.calls.filter(([command]) => command === 'api_cancel_summary')).toEqual([]);
    expect(timers.size).toBe(0);
    await show(response());
    expect(state.summaryStatus).toBe('processing');
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Finished summary' } });
    await tick();
    expect(state.summaryStatus).toBe('completed');
  });

  test('completion analytics retain the model used to start the attempt after settings change', async () => {
    const initial = response({ status: 'idle', start: null });
    await show(initial);
    await act(async () => state.handleGenerateSummary());
    configuredModel = 'different-model';
    await show(initial);
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Finished summary' } });
    await tick();
    expect(trackCompletion.mock.calls[0]?.slice(0, 3)).toEqual(['ollama', 'test', true]);
  });

  test('old in-flight poll cannot stop a resumed poll for the same process', async () => {
    let resolve!: (value: SummaryProcessResponse) => void;
    getSummary = () => new Promise(done => { resolve = done; });
    await show(response());
    await tick();
    await show(null);
    await show(response());
    await act(async () => resolve(response({ status: 'completed', data: { markdown: 'Finished summary' } })));
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Finished summary' } });
    await tick();
    expect(state.summaryStatus).toBe('completed');
    expect(text()).toContain('Finished summary');
  });
});

describe('generating on top of existing notes', () => {
  async function generate(options: Parameters<typeof state.handleGenerateSummary>[1]) {
    await show(response({ status: 'idle', start: null }));
    await act(async () => state.handleGenerateSummary('', options));
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Generated summary' } });
    await tick();
  }

  test('insert-below keeps the notes and appends the generated summary under them', async () => {
    await generate({ mode: 'insert-below', getCurrentNotesMarkdown: async () => 'My notes' });
    expect(state.summaryStatus).toBe('completed');
    const rendered = text();
    expect(rendered).toContain('My notes');
    expect(rendered.indexOf('My notes')).toBeLessThan(rendered.indexOf('Generated summary'));
  });

  test('insert-below with blank notes stores only the generated summary', async () => {
    await generate({ mode: 'insert-below', getCurrentNotesMarkdown: async () => '   ' });
    expect(text()).toContain('{\\"markdown\\":\\"Generated summary\\"');
  });

  test('merge replaces the notes with the generated summary', async () => {
    await generate({ mode: 'merge', getCurrentNotesMarkdown: async () => 'My notes' });
    expect(text()).toContain('Generated summary');
    expect(text()).not.toContain('My notes');
  });
});

describe('insert-below across leaving and returning mid-generation', () => {
  const pendingWithNotes = () => response({ status: 'pending', start: 'attempt-a', data: { markdown: 'My notes' } });
  const finish = async () => {
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Generated summary' } });
    await tick();
  };

  test('a resumed insert-below generation is combined with the live editor content', async () => {
    rememberInsertBelow('meeting-a', 'attempt-a');
    notesGetter = async () => 'My edited notes';
    await show(pendingWithNotes());
    await finish();

    expect(state.summaryStatus).toBe('completed');
    const rendered = text();
    expect(rendered).toContain('My edited notes');
    expect(rendered).not.toContain('My notes');
    expect(rendered.indexOf('My edited notes')).toBeLessThan(rendered.indexOf('Generated summary'));
    expect(persistSummary).toHaveBeenCalledTimes(1);
    expect((persistSummary.mock.calls[0]![0] as { markdown: string }).markdown).toBe('My edited notes\n\nGenerated summary');
    expect(wasInsertBelow('meeting-a', 'attempt-a')).toBe(false);
  });

  test('falls back to the notes the pending row holds when the editor is not mounted yet', async () => {
    rememberInsertBelow('meeting-a', 'attempt-a');
    notesGetter = async () => undefined;
    await show(pendingWithNotes());
    await finish();

    expect((persistSummary.mock.calls[0]![0] as { markdown: string }).markdown).toBe('My notes\n\nGenerated summary');
  });

  test('an empty editor is authoritative: cleared notes are not resurrected from the snapshot', async () => {
    rememberInsertBelow('meeting-a', 'attempt-a');
    notesGetter = async () => '';
    await show(pendingWithNotes());
    await finish();

    expect((persistSummary.mock.calls[0]![0] as { markdown: string }).markdown).toBe('Generated summary');
  });

  test('without a remembered mode the resumed generation replaces the notes, as merge does', async () => {
    notesGetter = async () => 'My edited notes';
    await show(pendingWithNotes());
    await finish();

    expect(text()).toContain('Generated summary');
    expect(text()).not.toContain('My edited notes');
    expect(persistSummary).not.toHaveBeenCalled();
  });

  test('starting an insert-below generation remembers it until the attempt ends', async () => {
    await show(response({ status: 'idle', start: null }));
    await act(async () => state.handleGenerateSummary('', { mode: 'insert-below', getCurrentNotesMarkdown: async () => 'Typed notes' }));
    expect(wasInsertBelow('meeting-a', 'attempt-a')).toBe(true);

    await finish();
    expect(wasInsertBelow('meeting-a', 'attempt-a')).toBe(false);
    expect((persistSummary.mock.calls[0]![0] as { markdown: string }).markdown).toBe('Typed notes\n\nGenerated summary');
  });

  test('a merge generation never touches the memory or persists a combination', async () => {
    await show(response({ status: 'idle', start: null }));
    await act(async () => state.handleGenerateSummary('', { mode: 'merge' }));
    expect(wasInsertBelow('meeting-a', 'attempt-a')).toBe(false);
    await finish();
    expect(persistSummary).not.toHaveBeenCalled();
  });

  test('a cancelled attempt forgets the remembered mode', async () => {
    rememberInsertBelow('meeting-a', 'attempt-a');
    await show(pendingWithNotes());
    getSummary = async () => response({ status: 'cancelled' });
    await tick();
    expect(wasInsertBelow('meeting-a', 'attempt-a')).toBe(false);
  });

  test('a failed save of the combination warns but keeps the generated result on screen', async () => {
    rememberInsertBelow('meeting-a', 'attempt-a');
    notesGetter = async () => 'My edited notes';
    persistSummary.mockImplementation(async () => { throw new Error('disk full'); });
    await show(pendingWithNotes());
    await finish();

    expect(state.summaryStatus).toBe('completed');
    expect(text()).toContain('Generated summary');
    expect(notify.mock.calls.some(call => String((call as unknown[])[0]).includes('could not be saved together with your notes'))).toBe(true);
  });

  test('remembering a new attempt drops entries left by earlier attempts on the same meeting', () => {
    rememberInsertBelow('meeting-a', 'old-attempt');
    rememberInsertBelow('meeting-b', 'other-meeting');
    rememberInsertBelow('meeting-a', 'new-attempt');
    expect(wasInsertBelow('meeting-a', 'old-attempt')).toBe(false);
    expect(wasInsertBelow('meeting-a', 'new-attempt')).toBe(true);
    expect(wasInsertBelow('meeting-b', 'other-meeting')).toBe(true);
  });
});

describe('undoing a generation that replaced your text', () => {
  type ToastAction = { label: string; onClick: () => void };
  const undoAction = (): ToastAction | undefined => {
    for (const call of [...notify.mock.calls].reverse()) {
      const options = (call as unknown[])[1] as { action?: ToastAction } | undefined;
      if (options?.action) return options.action;
    }
    return undefined;
  };
  const finish = async () => {
    getSummary = async () => response({ status: 'completed', data: { markdown: 'Generated summary' } });
    await tick();
  };
  const generate = async (options?: Parameters<typeof state.handleGenerateSummary>[1]) => {
    await show(response({ status: 'idle', start: null }));
    await act(async () => state.handleGenerateSummary('', options));
    await finish();
  };
  const savedMarkdown = (call: number) => (persistSummary.mock.calls[call]![0] as { markdown: string }).markdown;

  test('offers Undo, and Undo puts the previous text back and saves it', async () => {
    notesGetter = async () => 'My notes';
    await generate({ mode: 'merge' });
    expect(text()).toContain('Generated summary');

    const action = undoAction();
    expect(action?.label).toBe('Undo');
    await act(async () => action!.onClick());

    expect(text()).toContain('My notes');
    expect(text()).not.toContain('Generated summary');
    expect(persistSummary).toHaveBeenCalledTimes(1);
    expect(savedMarkdown(0)).toBe('My notes');
  });

  test('a plain regenerate over existing text is covered too', async () => {
    notesGetter = async () => 'My notes';
    await generate();
    expect(undoAction()?.label).toBe('Undo');
  });

  test('insert-below keeps the text, so there is nothing to undo', async () => {
    notesGetter = async () => 'My notes';
    await generate({ mode: 'insert-below', getCurrentNotesMarkdown: async () => 'My notes' });
    expect(undoAction()).toBeUndefined();
  });

  test('no Undo when there was no text to lose', async () => {
    notesGetter = async () => '   ';
    await generate({ mode: 'merge' });
    expect(undoAction()).toBeUndefined();
  });

  test('no Undo when the new summary is identical to the text it replaced', async () => {
    notesGetter = async () => 'Generated summary';
    await generate();
    expect(undoAction()).toBeUndefined();
  });

  test('a generation resumed after returning can be undone from the row\'s saved text', async () => {
    await show(response({ status: 'pending', start: 'attempt-a', data: { markdown: 'My notes' } }));
    await finish();
    const action = undoAction();
    expect(action?.label).toBe('Undo');
    await act(async () => action!.onClick());
    expect(savedMarkdown(0)).toBe('My notes');
  });

  test('Undo still restores the right meeting after you have moved on', async () => {
    notesGetter = async () => 'My notes';
    await generate({ mode: 'merge' });
    const action = undoAction();
    await show(null); // left the meeting; the toast is still on screen

    await act(async () => action!.onClick());
    expect(persistSummary).toHaveBeenCalledTimes(1);
    expect(savedMarkdown(0)).toBe('My notes');
  });

  test('a failed restore says so instead of pretending it worked', async () => {
    notesGetter = async () => 'My notes';
    persistSummary.mockImplementation(async () => { throw new Error('disk full'); });
    await generate({ mode: 'merge' });
    await act(async () => undoAction()!.onClick());

    expect(notify.mock.calls.some(call => String((call as unknown[])[0]).includes('Could not restore your previous text'))).toBe(true);
  });

  test('an editor that cannot be read does not break generation', async () => {
    notesGetter = async () => { throw new Error('editor unmounted'); };
    await generate({ mode: 'merge' });
    expect(state.summaryStatus).toBe('completed');
    expect(undoAction()).toBeUndefined();
  });
});
