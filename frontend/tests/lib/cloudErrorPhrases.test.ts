import { describe, expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { classifyCloudError, type CloudErrorKind } from '../../src/lib/cloudState';

// The core sends the UI error *text*, and `classifyCloudError` works out the kind from the words.
// That only holds while the sentences in `CloudError` (src-tauri/src/cloud_processing.rs) keep
// saying what the patterns look for. This reads those sentences from the Rust source, so
// rewording one fails here instead of quietly turning a plan or sign-in prompt into "other".
const source = readFileSync(join(import.meta.dir, '..', '..', 'src-tauri', 'src', 'cloud_processing.rs'), 'utf8');

function sentenceOf(variant: string): string {
  const match = source.match(new RegExp(`#\\[error\\("((?:[^"\\\\]|\\\\.)*)"(?:,[^\\]]*)?\\)\\]\\s*${variant}\\b`));
  if (!match) throw new Error(`CloudError::${variant} has no #[error("...")] in cloud_processing.rs`);
  return match[1].replace(/\{\}|\{[a-z_]+\}/g, '30');
}

const EXPECTED: Record<string, CloudErrorKind> = {
  NotSignedIn: 'sign_in_required',
  SignInRequired: 'sign_in_required',
  UpgradeRequired: 'upgrade_required',
  NoPlan: 'no_plan',
  QuotaExceeded: 'quota',
  Capacity: 'capacity',
  RateLimited: 'rate_limited',
};

describe('CloudError sentences and the UI classifier', () => {
  for (const [variant, kind] of Object.entries(EXPECTED)) {
    test(`${variant} is read as ${kind}`, () => {
      expect(classifyCloudError(sentenceOf(variant))).toBe(kind);
    });
  }
});
