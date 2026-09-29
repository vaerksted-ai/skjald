import { describe, expect, test } from 'bun:test';
import { showGenerateControl } from '../../src/lib/summary-generation-ui';

describe('when the top-bar generate control (and its Stop button) is shown', () => {
  test('shown while there is no summary yet', () => {
    expect(showGenerateControl(false, false)).toBe(true);
  });

  test('hidden once a summary exists and nothing is running', () => {
    expect(showGenerateControl(true, false)).toBe(false);
  });

  test('shown while generating with no summary', () => {
    expect(showGenerateControl(false, true)).toBe(true);
  });

  test('shown while regenerating over an existing summary, so it can be stopped', () => {
    expect(showGenerateControl(true, true)).toBe(true);
  });
});
