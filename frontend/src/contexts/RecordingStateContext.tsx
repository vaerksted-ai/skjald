'use client';

import React, { createContext, useContext, useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { recordingService } from '@/services/recordingService';

/**
 * Recording state, projected from the meeting-row lifecycle owned by Rust's
 * `StateStore`. Sole inputs:
 *   (a) `session-transition` Tauri events (T2 StateStore fires one per
 *       lifecycle mutation), and
 *   (b) the `get_current_session` Tauri command (T1/T6) at mount, so a
 *       refresh mid-`capturing` still shows `capturing`, not `idle`.
 *
 * Arch spec §6: no external `setStatus` writes, no polling. `duration` is
 * derived from `startedAt` on a rAF ticker that only runs while capturing —
 * no `setInterval` in the context.
 */

// Recording lifecycle status enum
export enum RecordingStatus {
  IDLE = 'idle',
  STARTING = 'starting',
  RECORDING = 'recording',
  STOPPING = 'stopping',
  PROCESSING_TRANSCRIPTS = 'processing',
  SAVING = 'saving',
  COMPLETED = 'completed',
  ERROR = 'error'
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
 *
 *  Exported for the projection unit test — no runtime consumer.
 */
export function statusFromTransition(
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

  // Duration derives from startedAt on demand. `nowMs` re-renders once per
  // rAF frame while capturing, so consumers observe a live duration without
  // a setInterval polling the context.
  const startedAtRef = useRef<number | null>(null);
  const rafRef = useRef<number | null>(null);
  const [nowMs, setNowMs] = useState<number>(() => Date.now());

  const startDurationTick = useCallback((startedAtIso: string | null) => {
    const startedMs = startedAtIso ? Date.parse(startedAtIso) : Date.now();
    startedAtRef.current = Number.isFinite(startedMs) ? startedMs : Date.now();
    if (typeof window === 'undefined' || rafRef.current != null) return;
    const tick = () => {
      if (startedAtRef.current == null) {
        rafRef.current = null;
        return;
      }
      setNowMs(Date.now());
      rafRef.current = window.requestAnimationFrame(tick);
    };
    rafRef.current = window.requestAnimationFrame(tick);
  }, []);

  const stopDurationTick = useCallback(() => {
    startedAtRef.current = null;
    if (rafRef.current != null && typeof window !== 'undefined') {
      window.cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
  }, []);

  const applyTransition = useCallback((payload: SessionTransitionPayload) => {
    setState(prev => {
      const status = statusFromTransition(payload.state, payload.finalizingStage);
      const isRecording = payload.state === 'capturing' || payload.state === 'finalizing';
      const isPaused = false;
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
      };
    });

    if (payload.state === 'capturing') {
      startDurationTick(payload.timestamp);
    } else if (
      payload.state === 'saved' || payload.state === 'failed' || payload.state === 'stopped'
    ) {
      stopDurationTick();
    }
  }, [startDurationTick, stopDurationTick]);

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

      // Retain legacy pause/resume events — pause is orthogonal to the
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
      stopDurationTick();
    };
    // primeFromBackend / applyTransition are stable via useCallback.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const contextValue = useMemo<RecordingStateContextType>(() => {
    const activeDuration =
      state.isRecording && startedAtRef.current != null
        ? (nowMs - startedAtRef.current) / 1000
        : null;
    return {
      ...state,
      activeDuration,
      recordingDuration: activeDuration,
      isStopping: state.status === RecordingStatus.STOPPING,
      isProcessing: state.status === RecordingStatus.PROCESSING_TRANSCRIPTS,
      isSaving: state.status === RecordingStatus.SAVING,
    };
  }, [state, nowMs]);

  return (
    <RecordingStateContext.Provider value={contextValue}>
      {children}
    </RecordingStateContext.Provider>
  );
}
