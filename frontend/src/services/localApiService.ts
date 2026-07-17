/**
 * Local API Service
 *
 * Handles all inbound-local-REST-API-related Tauri backend calls.
 * Pure 1-to-1 wrapper - no error handling changes, exact same behavior as direct invoke calls.
 */

import { invoke } from '@tauri-apps/api/core';

export interface LocalApiStatus {
  enabled: boolean;
  running: boolean;
  port: number;
  has_api_key: boolean;
  key_created_at: string | null;
}

export class LocalApiService {
  async getStatus(): Promise<LocalApiStatus> {
    return invoke<LocalApiStatus>('api_get_local_api_status');
  }

  /** Returns the new API key in plaintext if one was just generated (first enable), otherwise null. */
  async enable(): Promise<string | null> {
    return invoke<string | null>('api_enable_local_api');
  }

  async disable(): Promise<void> {
    return invoke<void>('api_disable_local_api');
  }

  async setPort(port: number): Promise<void> {
    return invoke<void>('api_set_local_api_port', { port });
  }

  /** Returns the new API key in plaintext. Shown once - it cannot be retrieved again. */
  async regenerateKey(): Promise<string> {
    return invoke<string>('api_regenerate_local_api_key');
  }
}

// Export singleton instance
export const localApiService = new LocalApiService();
