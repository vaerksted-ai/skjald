import { invoke } from '@tauri-apps/api/core';

export type ProcessOn = 'device' | 'cloud';

/** Settings › "Process on" (Rust: `cloud_processing`). */
export interface ProcessOnSetting {
  /** What the person chose. */
  chosen: ProcessOn;
  /** What happens to the audio: "device" whenever `available` is false. */
  effective: ProcessOn;
  /** Whether Cloud can be chosen at all: false until a client for the cloud service exists. */
  available: boolean;
}

export const processOnService = {
  get: () => invoke<ProcessOnSetting>('api_get_process_on'),
  /** Rejects with the core's message when the mode cannot be saved ("Cloud processing is not available yet."). */
  set: (mode: ProcessOn) => invoke<ProcessOnSetting>('api_set_process_on', { mode }),
};
