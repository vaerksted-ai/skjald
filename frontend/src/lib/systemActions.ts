/**
 * What the outside world can ask the recording screen to do (Live Activity buttons, Shortcuts,
 * the Lock Screen / Control Center Record button, the Action button) and what each means right
 * now. The mapping is pure so the recording screen's handler is one switch over the result.
 */
import type { RecordingSessionEventKind } from '@/services/recordingSessionService';

export type SystemAction =
  /** Drop a marker at the current time. */
  | 'mark'
  /** Stop and write up, like the in-app Stop. */
  | 'stop'
  /** Begin the record flow (announcement first when that is on). */
  | 'start'
  /** Send the newest outcome to the destination the person chose. */
  | 'send-last'
  | 'ignore';

export function systemActionFor(kind: RecordingSessionEventKind, isRecording: boolean): SystemAction {
  switch (kind) {
    case 'mark_requested':
      // A mark outside a recording has no time to mean.
      return isRecording ? 'mark' : 'ignore';
    case 'stop_requested':
      return isRecording ? 'stop' : 'ignore';
    case 'start_requested':
      // Already recording: a second Start (a double press of the Action button) does nothing.
      return isRecording ? 'ignore' : 'start';
    case 'send_last_requested':
      return 'send-last';
    default:
      return 'ignore';
  }
}
