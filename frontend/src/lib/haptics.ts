import { invoke } from '@tauri-apps/api/core';

export type HapticKind = 'light' | 'medium' | 'soft' | 'selection' | 'success' | 'warning' | 'error';

/** UIKit's `/iPhone|iPad/` check, once: the core command is a no-op elsewhere, so skip the IPC. */
const onIOS = typeof navigator !== 'undefined' && /iPhone|iPad|iPod/.test(navigator.userAgent);

/** Fire-and-forget system haptic on iOS. Never throws, never waits. */
export function haptic(kind: HapticKind = 'light'): void {
  if (!onIOS) return;
  invoke('ios_haptic', { kind }).catch(() => {});
}
