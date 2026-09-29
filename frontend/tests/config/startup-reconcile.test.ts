import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

// The startup hook in lib.rs cannot run without a Tauri app, and lib.rs is a file every
// upstream sync touches. This keeps a merge from silently dropping the call.
const lib = readFileSync(join(import.meta.dir, '..', '..', 'src-tauri/src/lib.rs'), 'utf8');

describe('startup reconciliation of interrupted summary attempts', () => {
  test('lib.rs fails attempts left pending by the previous run', () => {
    expect(lib).toContain('fail_interrupted_attempts');
  });

  test('it runs after the database is initialised', () => {
    const databaseReady = lib.indexOf('initialize_database_on_startup');
    const reconcile = lib.indexOf('fail_interrupted_attempts');
    expect(databaseReady).toBeGreaterThan(-1);
    expect(reconcile).toBeGreaterThan(databaseReady);
  });

  test('it completes before setup returns, so no window can poll a dead attempt first', () => {
    const reconcile = lib.indexOf('fail_interrupted_attempts');
    const block = lib.slice(reconcile - 200, reconcile + 200);
    expect(block).toContain('block_on');
  });
});
