import { invoke } from '@tauri-apps/api/core';
import { CALL_AUDIO_UNSUPPORTED, type CallAudioStatus } from '@/lib/callAudio';

/**
 * Other apps' audio on iOS (src-tauri/src/audio/ios_broadcast.rs). Both commands exist on every
 * platform; off iOS, and in an iOS build without the broadcast extension, the status says
 * unsupported and the screen shows nothing.
 */
export const callAudioService = {
  /** Never throws: a failed call (a browser, an old build) reads as unsupported. */
  async status(): Promise<CallAudioStatus> {
    try {
      return await invoke<CallAudioStatus>('call_audio_status');
    } catch {
      return CALL_AUDIO_UNSUPPORTED;
    }
  },

  /** Opens iOS's "Start Broadcast" sheet. The person still has to tap Start Broadcast there. */
  async startBroadcast(): Promise<void> {
    await invoke('call_audio_start_broadcast');
  },
};
