import { describe, expect, test } from 'bun:test';
import { create } from 'react-test-renderer';
import { SummaryStatusBanner } from '../../src/components/MeetingDetails/SummaryStatusBanner';

const render = (props: Parameters<typeof SummaryStatusBanner>[0]) => create(<SummaryStatusBanner {...props} />).toJSON();
const text = (props: Parameters<typeof SummaryStatusBanner>[0]) => JSON.stringify(render(props));

describe('summary status banner', () => {
  test('says nothing for a meeting that merely has saved notes or a summary', () => {
    expect(render({ status: 'completed', message: 'Summary completed' })).toBeNull();
  });

  test('says nothing when idle', () => {
    expect(render({ status: 'idle', message: '' })).toBeNull();
  });

  test.each(['processing', 'summarizing', 'regenerating'] as const)('shows progress while %s', (status) => {
    expect(text({ status, message: 'Working on it' })).toContain('Working on it');
  });

  test('shows the failure detail, not just a generic headline', () => {
    const rendered = text({ status: 'error', message: 'Error generating summary', error: 'Connection refused' });
    expect(rendered).toContain('Error generating summary');
    expect(rendered).toContain('Connection refused');
  });

  test('does not print an empty detail line for an error without text', () => {
    const rendered = render({ status: 'error', message: 'Error generating summary', error: null }) as { children: unknown[] };
    expect(rendered.children).toHaveLength(1);
  });

  test('never shows an old error message on a non-error banner', () => {
    expect(text({ status: 'processing', message: 'Working', error: 'stale failure' })).not.toContain('stale failure');
  });
});
