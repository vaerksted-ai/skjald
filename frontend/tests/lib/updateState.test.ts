import { describe, expect, test } from 'bun:test';

import { INITIAL_UPDATE_STATE, UpdateState, updateChip, updatePercent } from '../../src/lib/updateState';

const state = (patch: Partial<UpdateState>): UpdateState => ({ ...INITIAL_UPDATE_STATE, ...patch });

describe('updatePercent', () => {
  test('is null until the size is known, then rounds and caps at 100', () => {
    expect(updatePercent({ downloaded: 10, total: 0 })).toBeNull();
    expect(updatePercent({ downloaded: 1, total: 3 })).toBe(33);
    expect(updatePercent({ downloaded: 9, total: 3 })).toBe(100);
  });
});

describe('updateChip', () => {
  test('shows nothing when idle or only checking', () => {
    expect(updateChip(state({ phase: 'idle' }), false)).toBeNull();
    expect(updateChip(state({ phase: 'checking' }), false)).toBeNull();
  });

  test('shows the download as it goes, not clickable', () => {
    const chip = updateChip(state({ phase: 'downloading', downloaded: 50, total: 200 }), false);
    expect(chip?.label).toBe('Downloading update 25%');
    expect(chip?.disabled).toBe(true);
    expect(updateChip(state({ phase: 'downloading' }), false)?.label).toBe('Downloading update');
  });

  test('offers Restart once downloaded', () => {
    const chip = updateChip(state({ phase: 'ready', version: '1.4.0' }), false);
    expect(chip).toMatchObject({ label: 'Restart to update', action: 'restart', disabled: false });
    expect(chip?.hint).toContain('1.4.0');
  });

  test('never restarts into a recording', () => {
    const chip = updateChip(state({ phase: 'ready' }), true);
    expect(chip?.disabled).toBe(true);
    expect(chip?.hint).toContain('recording');
  });

  test('a failure can be retried', () => {
    const chip = updateChip(state({ phase: 'error', error: 'offline' }), false);
    expect(chip).toMatchObject({ action: 'retry', disabled: false, hint: 'offline' });
  });
});
