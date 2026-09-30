'use client';

import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useGlobalRecordingControls } from '@/hooks/useGlobalRecordingControls';
import { recordingSession } from '@/lib/recordingSession';
import { recordingSessionService } from '@/services/recordingSessionService';

/** Wall-clock start of the current interruption, for the gap's length. */
let interruptionStartedAt: number | null = null;

/**
 * Resumes after a phone call: reactivate the audio session iOS left inactive,
 * resume capture, and write the call as a gap in the transcript.
 */
export async function resumeAfterInterruption(): Promise<void> {
  const lost = interruptionStartedAt === null ? 0 : (Date.now() - interruptionStartedAt) / 1000;
  interruptionStartedAt = null;
  await recordingSessionService.reactivateAudio();
  try {
    await invoke('resume_recording');
  } catch (error) {
    console.error('[recording-session] resume after interruption failed:', error);
  }
  recordingSession.resumed(lost);
}

/** Ends an interruption without resuming (Stop and keep): the gap still counts. */
export function closeInterruption(): void {
  const lost = interruptionStartedAt === null ? 0 : (Date.now() - interruptionStartedAt) / 1000;
  interruptionStartedAt = null;
  recordingSession.resumed(lost);
}

/**
 * iPhone recording glue, mounted once in IosShell so it works on any screen:
 * - a phone call taking the microphone pauses the recording and opens the
 *   interruption card; the call ending (with iOS's "should resume") resumes;
 * - a low battery opens the same card while the recording carries on;
 * - Stop on the Live Activity stops the recording;
 * - the Live Activity starts, follows pause/resume, and ends with the recording.
 */
export function useRecordingSessionBridge(): void {
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { meetingTitle } = useTranscripts();
  const { stopRecording } = useGlobalRecordingControls();

  const live = useRef({ isRecording, isPaused, activeDuration, stopRecording });
  live.current = { isRecording, isPaused, activeDuration, stopRecording };

  useEffect(() => {
    const unlisten = recordingSessionService.onEvent(async (event) => {
      const now = live.current;
      switch (event.kind) {
        case 'interruption_began':
          if (!now.isRecording || now.isPaused) return;
          interruptionStartedAt = Date.now();
          recordingSession.interrupted(now.activeDuration ?? 0);
          try {
            await invoke('pause_recording');
          } catch (error) {
            console.error('[recording-session] pause on interruption failed:', error);
          }
          break;
        case 'interruption_ended':
          if (event.shouldResume && recordingSession.get().interruptedAt !== null) {
            await resumeAfterInterruption();
          }
          break;
        case 'low_battery':
          if (now.isRecording && typeof event.level === 'number') recordingSession.batteryLow(event.level);
          break;
        case 'stop_requested':
          if (recordingSession.get().interruptedAt !== null) closeInterruption();
          now.stopRecording();
          break;
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // Live Activity: started with the recording, updated on pause/resume, ended with it.
  const activityOn = useRef(false);
  useEffect(() => {
    const active = activeDuration ?? 0;
    const startedAtMs = Date.now() - active * 1000;
    if (isRecording && !activityOn.current) {
      activityOn.current = true;
      recordingSessionService.startActivity(startedAtMs, meetingTitle || 'Recording');
    } else if (isRecording) {
      recordingSessionService.updateActivity(isPaused, startedAtMs, active);
    } else if (activityOn.current) {
      activityOn.current = false;
      recordingSessionService.endActivity();
    }
    // activeDuration is polled every second; only pause/resume need an update.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isRecording, isPaused]);
}
