/**
 * Update Service
 *
 * Checks for a new version, downloads it in the background and keeps it ready,
 * so the person only has to restart. The state is an external store
 * (subscribe / getState) that the provider reads.
 */

import { check, Update } from '@tauri-apps/plugin-updater';
import { relaunch } from '@tauri-apps/plugin-process';
import { INITIAL_UPDATE_STATE, UpdateState } from '@/lib/updateState';

export type CheckResult = 'ready' | 'downloading' | 'up-to-date' | 'error';

/** A non-forced check within this time of the last one is skipped. */
const MIN_CHECK_GAP_MS = 3 * 60 * 60 * 1000;

export class UpdateService {
  private state: UpdateState = INITIAL_UPDATE_STATE;
  private listeners = new Set<() => void>();
  private update: Update | null = null;
  private busy = false;
  private lastCheckTime: number | null = null;

  getState = (): UpdateState => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  private set(next: UpdateState) {
    this.state = next;
    this.listeners.forEach((l) => l());
  }

  /**
   * Look for an update and, if there is one, start downloading it at once.
   * Resolves when the check is done; the download carries on afterwards and is
   * followed through the state. Nothing is installed here.
   */
  async checkForUpdates(force = false): Promise<CheckResult> {
    const { phase } = this.state;
    if (phase === 'ready') return 'ready';
    if (phase === 'downloading') return 'downloading';
    if (this.busy) return 'up-to-date';
    if (!force && this.lastCheckTime && Date.now() - this.lastCheckTime < MIN_CHECK_GAP_MS) {
      return 'up-to-date';
    }

    this.busy = true;
    this.lastCheckTime = Date.now();
    this.set({ ...INITIAL_UPDATE_STATE, phase: 'checking' });
    try {
      const found = await check();
      if (!found?.available) {
        this.update = null;
        this.set(INITIAL_UPDATE_STATE);
        return 'up-to-date';
      }
      this.update = found;
      this.set({ ...INITIAL_UPDATE_STATE, phase: 'downloading', version: found.version, body: found.body });
    } catch (error) {
      console.error('Failed to check for updates:', error);
      this.set({ ...INITIAL_UPDATE_STATE, phase: 'error', error: messageOf(error) });
      return 'error';
    } finally {
      this.busy = false;
    }

    void this.download();
    return 'downloading';
  }

  /** Download the update found by the last check. Also what Retry does. */
  async download(): Promise<void> {
    const update = this.update;
    if (!update || this.busy) return;
    this.busy = true;
    const { version, body } = this.state;
    this.set({ ...INITIAL_UPDATE_STATE, phase: 'downloading', version, body });
    let downloaded = 0;
    let total = 0;
    try {
      await update.download((event) => {
        if (event.event === 'Started') {
          total = event.data.contentLength ?? 0;
        } else if (event.event === 'Progress') {
          downloaded += event.data.chunkLength;
        } else {
          return;
        }
        this.set({ ...this.state, downloaded, total });
      });
      this.set({ ...this.state, phase: 'ready', downloaded: total, total });
    } catch (error) {
      console.error('Failed to download update:', error);
      this.set({ ...this.state, phase: 'error', error: messageOf(error) });
    } finally {
      this.busy = false;
    }
  }

  /** Install the downloaded update and relaunch. Only valid in `ready`. */
  async restart(): Promise<void> {
    if (this.state.phase !== 'ready' || !this.update) return;
    try {
      await this.update.install();
    } catch (error) {
      console.error('Failed to install update:', error);
      this.set({ ...this.state, phase: 'error', error: messageOf(error) });
      throw error;
    }
    await relaunch();
  }
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

// Export singleton instance
export const updateService = new UpdateService();
