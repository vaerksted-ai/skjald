/**
 * Sync Service
 *
 * Wraps the vaerksted-auth-and-sync M3 Tauri commands (`enable_sync`,
 * `get_sync_status`). Pure 1-to-1 wrapper, matching the conventions of
 * `calendarService.ts` / `localApiService.ts`.
 */

import { invoke } from '@tauri-apps/api/core';

export interface SyncStatus {
  enabled: boolean;
  device_id: string | null;
  identity_id: string | null;
  email: string | null;
  expires_at: string | null;
}

export class SyncService {
  /** Current local sync state -- reflects whether a valid (non-expired) device cert exists. */
  async getStatus(): Promise<SyncStatus> {
    return invoke<SyncStatus>('get_sync_status');
  }

  /**
   * Design doc §6 steps 2-3, given a completed Supabase sign-in (see
   * `lib/vaerksted-auth.ts`). Registers this device against the resulting
   * vaerksted identity and stores the returned device cert locally.
   */
  async enableSync(supabaseAccessToken: string, supabaseRefreshToken: string): Promise<SyncStatus> {
    return invoke<SyncStatus>('enable_sync', {
      supabaseAccessToken,
      supabaseRefreshToken,
    });
  }
}

export const syncService = new SyncService();
