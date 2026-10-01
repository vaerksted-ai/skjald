import { invoke } from '@tauri-apps/api/core';

/**
 * Whether Skjald may record the other side of a call (Settings > Recording > "Call audio").
 * `audio/call_audio_permission.rs`. On a Mac this is the "System Audio Recording" permission
 * (a Core Audio tap), not Screen Recording. `supported` is false where the platform has no
 * such permission to ask for: Windows and Linux record system audio without one, iPhone and
 * iPad cannot record it at all.
 */
export type CallAudioStatus = 'granted' | 'denied' | 'notRequested' | 'unsupported';

export interface CallAudioPermission {
  supported: boolean;
  status: CallAudioStatus;
}

export const permissionService = {
  getCallAudio: () => invoke<CallAudioPermission>('api_get_call_audio_permission'),

  /**
   * Shows the system prompt (about half a second) and, if the answer is still "denied",
   * opens System Settings. Resolves to the permission as it stands afterwards.
   */
  requestCallAudio: () => invoke<CallAudioPermission>('api_request_call_audio_permission'),
};
