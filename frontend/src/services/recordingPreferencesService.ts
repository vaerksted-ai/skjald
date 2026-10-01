import { invoke } from '@tauri-apps/api/core';

/**
 * The stored recording preferences (`get_recording_preferences` /
 * `set_recording_preferences`, audio/recording_preferences.rs). The setter takes the whole
 * object, so writers go through `update`, which merges into what is stored now instead of
 * into a possibly stale copy.
 */
export interface StoredRecordingPreferences {
  save_folder: string;
  auto_save: boolean;
  file_format: string;
  preferred_mic_device: string | null;
  preferred_system_device: string | null;
}

export const recordingPreferencesService = {
  get: () => invoke<StoredRecordingPreferences>('get_recording_preferences'),

  /** Writes `patch` over the stored preferences; resolves to what is stored now. */
  update: async (patch: Partial<StoredRecordingPreferences>): Promise<StoredRecordingPreferences> => {
    const next = { ...(await recordingPreferencesService.get()), ...patch };
    await invoke('set_recording_preferences', { preferences: next });
    return next;
  },

  /** Where recordings go when nothing was chosen. */
  defaultFolder: () => invoke<string>('get_default_recordings_folder_path'),

  /** Opens the recordings folder in the system's file manager (desktop only). */
  openFolder: () => invoke<void>('open_recordings_folder'),
};
