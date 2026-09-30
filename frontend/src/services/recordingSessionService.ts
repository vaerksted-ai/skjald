import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

/** Native recording-session events (frontend/src-tauri/src/recording_session.rs). */
export interface RecordingSessionEvent {
  kind: 'interruption_began' | 'interruption_ended' | 'stop_requested' | 'low_battery';
  shouldResume: boolean;
  /** Battery level 0..1, on `low_battery` only. */
  level?: number;
}

/**
 * Call interruptions and the Live Activity. All commands are no-ops off iOS,
 * and failures are logged rather than thrown: none of this may ever break a
 * recording.
 */
export const recordingSessionService = {
  onEvent: (handler: (e: RecordingSessionEvent) => void): Promise<UnlistenFn> =>
    listen<RecordingSessionEvent>('recording-session-event', (e) => handler(e.payload)),

  startActivity: (startedAtMs: number, title: string) =>
    invoke('recording_session_start_activity', { startedAtMs, title }).catch((e) =>
      console.warn('[recording-session] start activity failed:', e),
    ),

  updateActivity: (paused: boolean, startedAtMs: number, elapsedSeconds: number) =>
    invoke('recording_session_update_activity', { paused, startedAtMs, elapsedSeconds }).catch((e) =>
      console.warn('[recording-session] update activity failed:', e),
    ),

  endActivity: () =>
    invoke('recording_session_end_activity').catch((e) => console.warn('[recording-session] end activity failed:', e)),

  reactivateAudio: () =>
    invoke('recording_session_reactivate_audio').catch((e) =>
      console.warn('[recording-session] reactivate audio failed:', e),
    ),
};
