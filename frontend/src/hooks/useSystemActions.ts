'use client';

import { useEffect, useRef } from 'react';
import { systemActionFor, type SystemAction } from '@/lib/systemActions';
import { recordingSessionService, type RecordingSessionEventKind } from '@/services/recordingSessionService';

export interface SystemActionHandlers {
  isRecording: boolean;
  /** Live Activity Mark, Add a mark Shortcut: add a marker at the current recording time. */
  onMark: () => void;
  /** Lock Screen / Control Center Record button, Action button, Start recording Shortcut. */
  onStart: () => void;
  /** Send the last outcome Shortcut. */
  onSendLast: () => void;
}

/**
 * Acts on what the outside world asked for (see `lib/systemActions.ts`): mark, start, send the
 * last outcome. Stop is NOT handled here: it arrives as `stop_requested`, which the recording
 * session bridge already turns into the in-app Stop. Mount once, where the recording state lives.
 *
 * A cold launch from a Shortcut raises its event before any listener exists; the core keeps
 * `start_requested` and `send_last_requested` for a minute and this hook collects them on mount.
 */
export function useSystemActions(handlers: SystemActionHandlers) {
  const live = useRef(handlers);
  live.current = handlers;

  useEffect(() => {
    const run = (kind: RecordingSessionEventKind) => {
      const now = live.current;
      const action: SystemAction = systemActionFor(kind, now.isRecording);
      if (action === 'mark') now.onMark();
      else if (action === 'start') now.onStart();
      else if (action === 'send-last') now.onSendLast();
    };

    let cancelled = false;
    // Events that were kept for us; an event we hear below is also kept, so it is taken here
    // only if it came first (the core hands each out once, and we ignore repeats by timing).
    recordingSessionService.takePendingActions().then((kinds) => {
      if (!cancelled) kinds.forEach(run);
    });
    const unlisten = recordingSessionService.onEvent((event) => {
      if (event.kind === 'start_requested' || event.kind === 'send_last_requested') {
        // Heard live: take it off the core's list so a remount does not run it again.
        void recordingSessionService.takePendingActions();
      }
      run(event.kind);
    });
    return () => {
      cancelled = true;
      unlisten.then((fn) => fn());
    };
  }, []);
}
