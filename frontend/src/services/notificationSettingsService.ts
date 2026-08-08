/**
 * Notification Settings Service
 *
 * Thin wrapper around the `get_notification_settings`/`set_notification_settings` Tauri
 * commands (`frontend/src-tauri/src/notifications/commands.rs`). Pure 1-to-1 wrapper - no
 * error handling changes, exact same behavior as direct invoke calls.
 */

import { invoke } from '@tauri-apps/api/core';
import { NotificationSettings } from '@/contexts/ConfigContext';

export class NotificationSettingsService {
  async getSettings(): Promise<NotificationSettings> {
    return invoke<NotificationSettings>('get_notification_settings');
  }

  async setSettings(settings: NotificationSettings): Promise<void> {
    return invoke<void>('set_notification_settings', { settings });
  }
}

// Export singleton instance
export const notificationSettingsService = new NotificationSettingsService();
