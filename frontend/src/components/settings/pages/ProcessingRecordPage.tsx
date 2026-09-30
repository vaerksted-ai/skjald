'use client';

/**
 * Settings > Privacy & data > Processing record (sub-page `record`). Step 8; not reachable while
 * `ENABLE_PRIVACY_TOOLS` is off, and it draws nothing until then.
 *
 * Design rows (prototype `record`), all read-only ValueRows:
 * - "Processing record" ("The facts a record of processing asks for, filled in for you as the
 *   controller."): Controller, Processing, Legal basis, Storage, Recipients, Transfers, Training.
 * - "Audit trail · <session>": one ValueRow per event with its time ("Session started · consent
 *   3/4 · da, en", "Transcribed locally · 118 lines · no network", ...).
 */
export function ProcessingRecordPage() {
  return null;
}
