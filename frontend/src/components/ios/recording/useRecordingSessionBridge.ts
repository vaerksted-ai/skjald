'use client';

import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useRouter } from 'next/navigation';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useSystemActions } from '@/hooks/useSystemActions';
import { useWatchSync } from '@/hooks/useWatchSync';
import { sessionService } from '@/services/sessionService';
import { watchService } from '@/services/watchService';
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
 * - Stop on the Live Activity is performed by the core; the gap of a call is closed here;
 * - the Live Activity starts, follows pause/resume, and ends with the recording.
 */
export function useRecordingSessionBridge(): void {
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const { meetingTitle } = useTranscripts();
  const { stopRecording } = useGlobalRecordingControls();

  const { handleRecordingToggle } = useSidebar();
  const router = useRouter();

  const live = useRef({ isRecording, isPaused, activeDuration, stopRecording });
  live.current = { isRecording, isPaused, activeDuration, stopRecording };

  // The Watch's two webview-only facts (announcement line, next meeting), and what the Lock
  // Screen, Control Center, Shortcuts and the Action button ask for.
  useWatchSync();
  useSystemActions({
    isRecording,
    onStart: () => {
      if (!live.current.isRecording) handleRecordingToggle();
    },
    onAsk: () => router.push('/ask'),
    // "Send the last outcome": open the newest session with its Send popover.
    onSendLast: () => {
      void sessionService.getTimeline().then((sessions) => {
        const newest = [...sessions].sort((a, b) => Date.parse(b.startedAt) - Date.parse(a.startedAt))[0];
        if (newest) router.push(`/meeting-details?id=${encodeURIComponent(newest.id)}&tab=outcome&send=1`);
      });
    },
  });

  // "Open on iPhone" on the watch (Handoff) opens that session.
  useEffect(() => {
    const unlisten = watchService.onOpenSession((id) => router.push(`/meeting-details?id=${encodeURIComponent(id)}`));
    return () => {
      unlisten.then((fn) => fn());
    };
  }, [router]);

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
        case 'max_duration_reached':
          // The core does the stop itself (recording_session.rs): the webview may be suspended
          // or reloaded while the app is in the background. Here only the call gap is closed;
          // `recording-stop-complete` then runs the save.
          if (recordingSession.get().interruptedAt !== null) closeInterruption();
          break;
      }
    });
    return () => {
      unlisten.then((fn) => fn());
    };
  }, []);

  // The Mac slept with a recording open (a lid closed after the meeting): the audio device went away with it and what is
  // left is silence, so the recording is finished like a Stop and kept, and the person is told why.
  useEffect(() => {
    const unlisten = listen<{ sleptSeconds?: number }>('recording-slept', () => {
      if (!live.current.isRecording) return;
      toast('The Mac went to sleep, so the recording was stopped and kept', {
        description: 'Everything up to then is saved. Press Record to start again.',
      });
      live.current.stopRecording();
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
