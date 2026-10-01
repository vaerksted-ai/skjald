'use client';

import React, { useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useRecordingStop } from '@/hooks/useRecordingStop';
import { recordingSessionService } from '@/services/recordingSessionService';

/**
 * RecordingPostProcessingProvider
 *
 * This provider handles post-processing when recording stops from any source:
 * - Tray menu stop
 * - Global keyboard shortcut
 * - Overlay stop button
 * - Main UI stop button
 *
 * It listens for the 'recording-stop-complete' event from Rust backend
 * and triggers the full post-processing flow (save to database, navigate, analytics)
 * regardless of which page the user is currently on.
 */
export function RecordingPostProcessingProvider({ children }: { children: React.ReactNode }) {
  // No-op functions since the global RecordingStateContext already handles state updates
  // These are only needed for the hook's local component state management
  const setIsRecording = () => { };
  const setIsRecordingDisabled = () => { };

  const {
    handleRecordingStop,
  } = useRecordingStop(setIsRecording, setIsRecordingDisabled);

  useEffect(() => {
    let unlistenFn: (() => void) | undefined;

    const setupListener = async () => {
      try {
        // Listen for recording-stop-complete event from Rust
        unlistenFn = await listen<boolean>('recording-stop-complete', (event) => {
          console.log('[RecordingPostProcessing] Received recording-stop-complete event:', event.payload);

          // Heard live: clear the core's note so a later foreground does not save twice.
          void recordingSessionService.takePendingStop();
          void recordingSessionService.takeStoppedInfo();

          // Call the post-processing handler
          // event.payload is the callApi boolean (true for normal stops)
          handleRecordingStop(event.payload);
        });

        console.log('[RecordingPostProcessing] Event listener set up successfully');
      } catch (error) {
        console.error('[RecordingPostProcessing] Failed to set up event listener:', error);
      }
    };

    setupListener();

    // A Stop from the Live Activity / Shortcuts while the webview was suspended: the event
    // was missed, so collect it now (mount) and whenever the app returns to the foreground.
    const collectMissedStop = () => {
      recordingSessionService.takePendingStop().then(async (pending) => {
        if (!pending) return;
        // The event that carries the folder path was missed too; without it the save is skipped
        // ("nothing to save") and the take is left to the recovery card.
        const info = await recordingSessionService.takeStoppedInfo();
        if (info) {
          const keep = (key: string, value?: string | null) => {
            if (value) sessionStorage.setItem(key, value);
          };
          keep('last_recording_folder_path', info.folder_path);
          keep('last_recording_meeting_name', info.meeting_name);
          keep('last_recording_platform', info.platform);
          keep('last_recording_started_at', info.started_at);
          keep('last_recording_ended_at', info.ended_at);
        }
        handleRecordingStop(true);
      });
    };
    collectMissedStop();
    const onVisible = () => {
      if (document.visibilityState === 'visible') collectMissedStop();
    };
    document.addEventListener('visibilitychange', onVisible);

    return () => {
      document.removeEventListener('visibilitychange', onVisible);
      if (unlistenFn) {
        console.log('[RecordingPostProcessing] Cleaning up event listener');
        unlistenFn();
      }
    };
  }, [handleRecordingStop]);

  return <>{children}</>;
}
