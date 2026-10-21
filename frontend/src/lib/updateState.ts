/**
 * What the app knows about an update, and how the title bar words it.
 * Pure, so it is tested without Tauri (tests/lib/updateState.test.ts).
 */

export type UpdatePhase = 'idle' | 'checking' | 'downloading' | 'ready' | 'error';

export interface UpdateState {
  phase: UpdatePhase;
  /** The version being fetched or waiting to be installed. */
  version?: string;
  /** Release notes of that version. */
  body?: string;
  downloaded: number;
  total: number;
  /** Set in `error`: why the download or install failed. */
  error?: string;
}

export const INITIAL_UPDATE_STATE: UpdateState = { phase: 'idle', downloaded: 0, total: 0 };

/** 0-100, or null while the size is not known yet. */
export function updatePercent(state: Pick<UpdateState, 'downloaded' | 'total'>): number | null {
  if (state.total <= 0) return null;
  return Math.min(100, Math.round((state.downloaded / state.total) * 100));
}

export type UpdateChipAction = 'restart' | 'retry' | 'none';

export interface UpdateChip {
  label: string;
  action: UpdateChipAction;
  /** Shown as a tooltip, and says why the chip is disabled. */
  hint: string;
  disabled: boolean;
}

/**
 * The title-bar chip for a state, or null when there is nothing to show
 * (nothing found, or only a check running). A recording blocks Restart:
 * installing relaunches the app and would end the take.
 */
export function updateChip(state: UpdateState, recording: boolean): UpdateChip | null {
  switch (state.phase) {
    case 'downloading': {
      const pct = updatePercent(state);
      return {
        label: pct === null ? 'Downloading update' : `Downloading update ${pct}%`,
        action: 'none',
        hint: 'The new version downloads in the background. Keep working.',
        disabled: true,
      };
    }
    case 'ready':
      return recording
        ? {
            label: 'Update ready',
            action: 'restart',
            hint: 'Restart after the recording has stopped.',
            disabled: true,
          }
        : {
            label: 'Restart to update',
            action: 'restart',
            hint: state.version ? `Version ${state.version} is downloaded.` : 'The update is downloaded.',
            disabled: false,
          };
    case 'error':
      return {
        label: 'Update failed. Retry',
        action: 'retry',
        hint: state.error ?? 'The update could not be downloaded.',
        disabled: false,
      };
    default:
      return null;
  }
}
