'use client';

/**
 * Settings > Privacy & data > Someone asked to be removed (sub-page `erase`). Step 8; not
 * reachable while `ENABLE_PRIVACY_TOOLS` is off, and it draws nothing until then.
 *
 * Design rows (prototype `erase`):
 * - "Who asked" ("Find every place a person appears. The search runs on this <device>."):
 *   InputRow "Name" (a line counting sessions, lines and voice prints once typed).
 * - "How far to go": one ButtonRow per mode (replace the name, remove their lines, delete
 *   sessions; "Selected" / "Choose").
 * - "Confirm" (held sessions are skipped and listed in the receipt; a legal hold outranks a
 *   deletion request): ButtonRow "Apply to every match", then "Done" with "Receipt saved".
 */
export function ErasePage() {
  return null;
}
