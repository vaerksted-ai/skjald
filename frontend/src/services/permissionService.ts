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

/** The microphone as the system holds it. Windows and Linux have no such gate and say `authorized`. */
export type MicrophoneStatus = 'authorized' | 'denied' | 'not_determined';

export const permissionService = {
  /** Reads the microphone permission without asking for it. */
  getMicrophone: () => invoke<MicrophoneStatus>('get_microphone_permission'),

  /** Shows the system prompt the first time; resolves to whether the microphone is usable. */
  requestMicrophone: () => invoke<boolean>('trigger_microphone_permission'),

  getCallAudio: () => invoke<CallAudioPermission>('api_get_call_audio_permission'),

  /**
   * Shows the system prompt (about half a second) and, if the answer is still "denied",
   * opens System Settings. Resolves to the permission as it stands afterwards.
   */
  requestCallAudio: () => invoke<CallAudioPermission>('api_request_call_audio_permission'),
};
