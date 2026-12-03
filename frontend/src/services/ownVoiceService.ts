import { invoke } from '@tauri-apps/api/core';

/** Teaching Skjald the owner's own voice, so it is recognised as "Me" in meetings. Desktop only for now. */
export const ownVoiceService = {
  /** Whether a voice print of the owner is saved. */
  status: (): Promise<boolean> => invoke('own_voice_status'),

  /** Records the microphone for `seconds` and saves the take as the owner's voice print. Rejects with a sentence to show. */
  record: (seconds: number): Promise<void> => invoke('own_voice_record', { seconds }),

  /** Removes the owner's voice print. */
  forget: (): Promise<void> => invoke('own_voice_forget'),
};
