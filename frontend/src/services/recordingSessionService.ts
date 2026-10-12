import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

/**
 * `stop_requested` is the Live Activity's Stop (and Stop and write up); `start_requested` the Record button on the Lock
 * Screen / Control Center, the Action button and the Start recording Shortcut;
 * `send_last_requested` the Send the last outcome Shortcut; `ask_requested` the Ask Shortcut. See `lib/systemActions.ts`.
 */
export type RecordingSessionEventKind =
  | 'interruption_began'
  | 'interruption_ended'
  | 'stop_requested'
  | 'max_duration_reached'
  | 'low_battery'
  | 'start_requested'
  | 'send_last_requested'
  | 'ask_requested';

/** Native recording-session events (frontend/src-tauri/src/recording_session.rs). */
export interface RecordingSessionEvent {
  kind: RecordingSessionEventKind;
  shouldResume: boolean;
  /** Battery level 0..1, on `low_battery` only. */
  level?: number;
}

/**
 * Call interruptions and the Live Activity. All commands are no-ops off iOS,
 * and failures are logged rather than thrown: none of this may ever break a
 * recording.
 */
export interface StoppedInfo {
  folder_path?: string | null;
  meeting_name?: string | null;
  platform?: string | null;
  started_at?: string | null;
  ended_at?: string | null;
}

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

  /** A Stop the core did while the webview was away, not yet saved. Returns true once. */
  takePendingStop: (): Promise<boolean> =>
    invoke<boolean>('recording_session_take_pending_stop').catch(() => false),
  /**
   * The `recording-stopped` payload of the last Stop, once. A webview that was suspended during a
   * Stop from outside never heard the event; without the folder path it would save nothing.
   */
  takeStoppedInfo: (): Promise<StoppedInfo | null> =>
    invoke<StoppedInfo | null>('recording_session_take_stopped_info').catch(() => null),
  peekPendingStop: (): Promise<boolean> =>
    invoke<boolean>('recording_session_peek_pending_stop').catch(() => false),
  /**
   * What a Shortcut or the Action button asked for before this listener existed (a cold launch):
   * `start_requested` and `send_last_requested`, each once, at most a minute old. Call once on
   * mount, and handle the result like the matching events.
   */
  takePendingActions: (): Promise<RecordingSessionEventKind[]> =>
    invoke<RecordingSessionEventKind[]>('recording_session_take_pending_actions').catch(() => []),

  reactivateAudio: () =>
    invoke('recording_session_reactivate_audio').catch((e) =>
      console.warn('[recording-session] reactivate audio failed:', e),
    ),
};
