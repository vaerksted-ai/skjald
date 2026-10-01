/**
 * Pure copy and helpers for the non-blocking import (design handoff v5.1, "Import"):
 * Start closes the sheet, a progress row sits at the top of Home, and completion
 * becomes one italic line.
 */

/** The core's raw stage keys, said the way the design handoff says them. */
export const IMPORT_STAGE_LABELS: Record<string, string> = {
  copying: 'Copying the file',
  decoding: 'Decoding audio',
  resampling: 'Decoding audio',
  vad: 'Transcribing on device',
  transcribing: 'Transcribing on device',
  saving: 'Saving the session',
};

export function importStageLabel(stage: string | null | undefined): string {
  if (!stage) return 'Reading the file where it sits.';
  return IMPORT_STAGE_LABELS[stage] ?? stage;
}

export function stripExtension(filename: string): string {
  return filename.replace(/\.[^.]+$/, '');
}

/** Progress clamped to a whole 0-100 for the bar. */
export function importPercent(value: number | null | undefined): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(100, Math.round(value)));
}

/** The line that replaces the progress row. `wrote` is false when the outcome was not written. */
export function importDoneLine(name: string, wrote: boolean): string {
  return wrote ? `${name} is written up.` : `${name} is imported.`;
}

/** The WATCH tag on a Home row: sessions the Watch recorded and handed over. */
export function isWatchSource(source: string | null | undefined): boolean {
  return (source ?? '').trim().toLowerCase() === 'watch';
}
