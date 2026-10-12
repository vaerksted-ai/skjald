/**
 * What the outside world can ask the recording screen to do (Live Activity Stop, Shortcuts,
 * the Lock Screen / Control Center Record button, the Action button) and what each means right
 * now. The mapping is pure so the recording screen's handler is one switch over the result.
 */
import type { RecordingSessionEventKind } from '@/services/recordingSessionService';

export type SystemAction =
  /** Stop and write up, like the in-app Stop. */
  | 'stop'
  /** Begin the record flow (announcement first when that is on). */
  | 'start'
  /** Send the newest outcome to the destination the person chose. */
  | 'send-last'
  /** Open Ask across every kept session. */
  | 'ask'
  | 'ignore';

export function systemActionFor(kind: RecordingSessionEventKind, isRecording: boolean): SystemAction {
  switch (kind) {
    case 'stop_requested':
      return isRecording ? 'stop' : 'ignore';
    case 'start_requested':
      // Already recording: a second Start (a double press of the Action button) does nothing.
      return isRecording ? 'ignore' : 'start';
    case 'send_last_requested':
      return 'send-last';
    case 'ask_requested':
      return 'ask';
    default:
      return 'ignore';
  }
}
