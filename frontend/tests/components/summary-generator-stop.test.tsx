import { describe, expect, mock, test } from 'bun:test';
import { create } from 'react-test-renderer';

// Radix's tooltip trigger touches window when clicked; Bun has no DOM.
(globalThis as Record<string, unknown>).window = globalThis;

const originalCore = { ...await import('@tauri-apps/api/core') };
mock.module('@tauri-apps/api/core', () => ({ ...originalCore, invoke: async () => null }));
mock.module('../../src/lib/analytics', () => ({ default: new Proxy({}, { get: () => () => {} }) }));
mock.module('../../src/hooks/usePlatform', () => ({ useIsIOSPhone: () => false }));

const { SummaryGeneratorButtonGroup } = await import('../../src/components/MeetingDetails/SummaryGeneratorButtonGroup');

type Status = Parameters<typeof SummaryGeneratorButtonGroup>[0]['summaryStatus'];
const tree = (summaryStatus: Status, onStopGeneration = () => {}) =>
  create(
    <SummaryGeneratorButtonGroup
      modelConfig={{ provider: 'ollama', model: 'test', whisperModel: 'base' }}
      setModelConfig={() => {}}
      onSaveModelConfig={async () => {}}
      onGenerateSummary={async () => {}}
      onStopGeneration={onStopGeneration}
      customPrompt=""
      summaryStatus={summaryStatus}
    />,
  );

// Only the running state is rendered here: the idle state is a Radix dropdown that needs a DOM.
describe('the generate control while a generation runs', () => {
  test.each(['processing', 'summarizing', 'regenerating'] as const)('offers Stop while %s', (status) => {
    expect(JSON.stringify(tree(status).toJSON())).toContain('Stop summary generation');
  });

  test('clicking Stop calls the stop handler', () => {
    const onStop = mock(() => {});
    tree('regenerating', onStop).root.findByProps({ 'aria-label': 'Stop summary generation' }).props.onClick({ defaultPrevented: false });
    expect(onStop).toHaveBeenCalledTimes(1);
  });
});
