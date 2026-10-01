import { isImportableExtension } from '@/constants/audioFormats';
import type { DeviceKind } from '@/hooks/usePlatform';

/**
 * A file another app sent to Skjald (iOS "Open in" / Share, macOS Open With, a Dock drop).
 * The core copies it into its import inbox and keeps the path until the webview takes it
 * (`import_take_pending_file`); these are the pure rules for what the webview does with it.
 */

/** Pure: is `path` something the importer reads (by extension; the core validates the rest)? */
export function isOpenablePath(path: string | null | undefined): path is string {
  if (!path) return false;
  const name = path.split(/[\\/]/).pop() ?? '';
  const dot = name.lastIndexOf('.');
  if (dot <= 0 || dot === name.length - 1) return false;
  return isImportableExtension(name.slice(dot + 1).toLowerCase());
}

export type OpenedAction = 'ignore' | 'wait' | 'open';

export interface OpenedState {
  /** The queued path, if any. */
  path: string | null;
  /** Recording, starting or stopping: never interrupt it. */
  recording: boolean;
  /** An import is running; the sheet would only say "One at a time". */
  importing: boolean;
}

/** Pure: open the sheet now, hold the file until the recording or import ends, or drop it. */
export function nextOpenedAction({ path, recording, importing }: OpenedState): OpenedAction {
  if (!isOpenablePath(path)) return 'ignore';
  return recording || importing ? 'wait' : 'open';
}

/** The line shown when the file has to wait; null when it opens at once. */
export function openedWaitNotice(state: Pick<OpenedState, 'recording' | 'importing'>): string | null {
  if (state.recording) return 'Your file is ready. It opens when this recording is done.';
  if (state.importing) return 'Your file is ready. It opens when the current import is done.';
  return null;
}

/** "Or share any audio file to Skjald..." works where the OS has document types for us. */
export function shareFooterVisible(kind: DeviceKind): boolean {
  return kind === 'iphone' || kind === 'ipad' || kind === 'mac';
}

export const SHARE_FOOTER = 'Or share any audio file to Skjald from another app.';
