'use client';

import React, { createContext, useContext, useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { recordingService } from '@/services/recordingService';

/**
 * Recording state, projected from the meeting-row lifecycle owned by
 * Rust's `StateStore`. This context is a *projection consumer*: every field
 * value comes from either
 *   (a) a `session-transition` Tauri event (T2 StateStore fires one per
 *       lifecycle mutation), or
 *   (b) the initial `get_current_session` Tauri command (T6) at mount, which
 *       reads the most-recent live meeting row so refresh mid-`capturing`
 *       still shows `capturing`, not `idle`.
 *
 * Historical `setStatus(...)` writes and the 500ms `syncWithBackend` poll
 * are retained as *optimistic-only* fallbacks so today's stop-flow
 * sequencing (`STOPPING → PROCESSING → SAVING`) still renders in the
 * moments before the next `session-transition` arrives. Once T5 wires up
 * device-loss and every finalize sub-stage, the projection is authoritative
 * and these fallbacks can be removed in a follow-up.
 */

// Recording lifecycle status enum
export enum RecordingStatus {
  IDLE = 'idle',                          // Not recording
  STARTING = 'starting',                  // Initiating recording
  RECORDING = 'recording',                // Active recording
  STOPPING = 'stopping',                  // Stop initiated, waiting for backend
  PROCESSING_TRANSCRIPTS = 'processing',  // Transcription completion wait
  SAVING = 'saving',                      // Saving to database
  COMPLETED = 'completed',                // Successfully saved
  ERROR = 'error'                         // Error occurred
}

interface RecordingState {
  isRecording: boolean;
  isPaused: boolean;
  isActive: boolean;
  recordingDuration: number | null;
  activeDuration: number | null;
  status: RecordingStatus;
  statusMessage?: string;
  /** id of the meeting currently in a live lifecycle state, or null. */
  currentMeetingId: string | null;
}

interface RecordingStateContextType extends RecordingState {
  /**
   * Optimistic override for the stop-flow sequencing. Post-T5 the
   * `session-transition` stream drives `status` unaided; this setter is
   * kept during the migration so hooks that still call it don't need to
   * be rewired all at once. New consumers should NOT call this.
   * @deprecated migrating to `session-transition` projection.
   */
  setStatus: (status: RecordingStatus, message?: string) => void;
  isStopping: boolean;
  isProcessing: boolean;
  isSaving: boolean;
}

const RecordingStateContext = createContext<RecordingStateContextType | null>(null);

export const useRecordingState = () => {
  const context = useContext(RecordingStateContext);
  if (!context) {
    throw new Error('useRecordingState must be used within a RecordingStateProvider');
  }
  return context;
};

/** Frozen contract: T2 StateStore's session-transition event payload. */
interface SessionTransitionPayload {
  meetingId: string;
  state: 'intended' | 'capturing' | 'finalizing' | 'saved' | 'failed' | 'stopped';
  intentSource?: string;
  failureReason?: string;
  finalizingStage?: 'stopping' | 'processing' | 'saving';
  timestamp: string;
}

interface CurrentSessionResponse {
  meeting_id: string;
  state: string;
  finalizing_stage: string | null;
  started_at: string | null;
}

/** Map lifecycle `state` (+ optional `finalizing_stage`) to the legacy
 *  `RecordingStatus` enum so existing consumers (Sidebar, RecordingStatusBar,
 *  useGlobalRecordingControls) keep rendering off the same values.
 */
function statusFromTransition(
  state: SessionTransitionPayload['state'],
  finalizingStage?: SessionTransitionPayload['finalizingStage'],
): RecordingStatus {
  switch (state) {
    case 'intended': return RecordingStatus.STARTING;
    case 'capturing': return RecordingStatus.RECORDING;
    case 'finalizing':
      if (finalizingStage === 'processing') return RecordingStatus.PROCESSING_TRANSCRIPTS;
      if (finalizingStage === 'saving') return RecordingStatus.SAVING;
      return RecordingStatus.STOPPING;
    case 'saved': return RecordingStatus.COMPLETED;
    case 'stopped': return RecordingStatus.COMPLETED;
    case 'failed': return RecordingStatus.ERROR;
  }
}

export function RecordingStateProvider({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<RecordingState>({
    isRecording: false,
    isPaused: false,
    isActive: false,
    recordingDuration: null,
    activeDuration: null,
    status: RecordingStatus.IDLE,
    statusMessage: undefined,
    currentMeetingId: null,
  });

  // Duration ticker runs only while `capturing` — arch spec §6 note that
  // booleans/durations derive from the same event stream + a scoped effect.
  const durationTickerRef = useRef<NodeJS.Timeout | null>(null);
  const startedAtRef = useRef<number | null>(null);

  const setStatus = useCallback((status: RecordingStatus, message?: string) => {
    // Kept as an optimistic override during the migration; new consumers
    // should not call this.
    console.debug(`[RecordingState] optimistic setStatus → ${status}`, message || '');
    setState(prev => ({ ...prev, status, statusMessage: message }));
  }, []);

  const stopDurationTicker = useCallback(() => {
    if (durationTickerRef.current) {
      clearInterval(durationTickerRef.current);
      durationTickerRef.current = null;
    }
    startedAtRef.current = null;
  }, []);

  const startDurationTicker = useCallback((startedAtIso: string | null) => {
    stopDurationTicker();
    const startedMs = startedAtIso ? Date.parse(startedAtIso) : Date.now();
    startedAtRef.current = Number.isFinite(startedMs) ? startedMs : Date.now();
    durationTickerRef.current = setInterval(() => {
      if (startedAtRef.current == null) return;
      const active = (Date.now() - startedAtRef.current) / 1000;
      setState(prev => ({ ...prev, activeDuration: active, recordingDuration: active }));
    }, 500);
  }, [stopDurationTicker]);

  const applyTransition = useCallback((payload: SessionTransitionPayload) => {
    setState(prev => {
      const status = statusFromTransition(payload.state, payload.finalizingStage);
      const isRecording = payload.state === 'capturing' || payload.state === 'finalizing';
      const isPaused = false; // pause is a separate concern; retained from legacy events
      const isActive = payload.state === 'capturing';
      return {
        ...prev,
        status,
        statusMessage: payload.state === 'failed' ? payload.failureReason : prev.statusMessage,
        isRecording,
        isPaused,
        isActive,
        currentMeetingId:
          payload.state === 'saved' || payload.state === 'failed' || payload.state === 'stopped'
            ? null
            : payload.meetingId,
        activeDuration: isRecording ? prev.activeDuration : null,
        recordingDuration: isRecording ? prev.recordingDuration : null,
      };
    });

    if (payload.state === 'capturing') {
      // started_at isn't in the transition payload for capturing — but the
      // transition itself IS the started_at, so tick from now.
      startDurationTicker(payload.timestamp);
    } else if (
      payload.state === 'saved' || payload.state === 'failed' || payload.state === 'stopped'
    ) {
      stopDurationTicker();
    }
  }, [startDurationTicker, stopDurationTicker]);

  // Mount priming: read the current live row so a refresh mid-capturing
  // shows capturing, not idle (Magnus's vanishing-session regression fix).
  const primeFromBackend = useCallback(async () => {
    try {
      const session = await invoke<CurrentSessionResponse | null>('get_current_session');
      if (!session) return;
      const stateVal = session.state as SessionTransitionPayload['state'];
      applyTransition({
        meetingId: session.meeting_id,
        state: stateVal,
        finalizingStage: session.finalizing_stage as SessionTransitionPayload['finalizingStage'],
        timestamp: session.started_at ?? new Date().toISOString(),
      });
    } catch (err) {
      console.debug('[RecordingState] get_current_session not available yet:', err);
      // Legacy fallback for versions of the app that haven't shipped
      // `get_current_session` yet: read the boolean state.
      try {
        const backendState = await recordingService.getRecordingState();
        setState(prev => ({
          ...prev,
          isRecording: backendState.is_recording,
          isPaused: backendState.is_paused,
          isActive: backendState.is_active,
          recordingDuration: backendState.recording_duration,
          activeDuration: backendState.active_duration,
        }));
      } catch (fallbackErr) {
        console.error('[RecordingState] Fallback state read failed:', fallbackErr);
      }
    }
  }, [applyTransition]);

  // Subscribe to session-transition (the arch-spec §6 single stream).
  useEffect(() => {
    const unsubscribers: (() => void)[] = [];

    const subscribe = async () => {
      const unlistenTransition = await listen<SessionTransitionPayload>(
        'session-transition',
        (event) => {
          console.debug('[RecordingState] session-transition:', event.payload);
          applyTransition(event.payload);
        },
      );
      unsubscribers.push(unlistenTransition);

      // Retain the legacy pause/resume events — pause is orthogonal to the
      // lifecycle state machine and still comes off the old channel.
      const unlistenPaused = await recordingService.onRecordingPaused(() => {
        setState(prev => ({ ...prev, isPaused: true, isActive: false }));
      });
      unsubscribers.push(unlistenPaused);
      const unlistenResumed = await recordingService.onRecordingResumed(() => {
        setState(prev => ({ ...prev, isPaused: false, isActive: prev.isRecording }));
      });
      unsubscribers.push(unlistenResumed);
    };

    subscribe().catch((err) => console.error('[RecordingState] subscribe failed:', err));
    primeFromBackend();

    return () => {
      unsubscribers.forEach(u => u());
      stopDurationTicker();
    };
    // primeFromBackend / applyTransition are stable via useCallback.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const contextValue = useMemo(() => ({
    ...state,
    setStatus,
    isStopping: state.status === RecordingStatus.STOPPING,
    isProcessing: state.status === RecordingStatus.PROCESSING_TRANSCRIPTS,
    isSaving: state.status === RecordingStatus.SAVING,
  }), [state, setStatus]);

  return (
    <RecordingStateContext.Provider value={contextValue}>
      {children}
    </RecordingStateContext.Provider>
  );
}
