'use client';

import { useEffect, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import Analytics from '@/lib/analytics';

interface RecordingControlsProps {
  onRecordingStop: (callApi?: boolean) => void;
  onTranscriptionError?: (message: string) => void;
}

// Purely non-visual now: owns the transcript-error / transcription-error / speech-detected
// listeners for the active recording session. Start/pause/stop live in the Sidebar footer
// (see useGlobalRecordingControls), which is the app's single entry point for those actions.
export const RecordingControls: React.FC<RecordingControlsProps> = ({
  onRecordingStop,
  onTranscriptionError,
}) => {
  const [, setTranscriptionErrors] = useState(0);
  const [, setSpeechDetected] = useState(false);

  // Tauri readiness check retired alongside the `is_recording` IPC command
  // (T5 lifecycle cutover). Recording readiness is now reflected in
  // `useRecordingState()` from the projection; if Tauri isn't up, every
  // subsequent invoke() surfaces its own error naturally.

  useEffect(() => {
    console.log('Setting up recording event listeners');
    let unsubscribes: (() => void)[] = [];

    const setupListeners = async () => {
      try {
        // Transcript error listener - handles both regular and actionable errors
        const transcriptErrorUnsubscribe = await listen('transcript-error', (event) => {
          console.log('transcript-error event received:', event);
          console.error('Transcription error received:', event.payload);
          const errorMessage = event.payload as string;

          Analytics.trackTranscriptionError(errorMessage);

          setTranscriptionErrors(prev => prev + 1);
          console.log('Calling onRecordingStop(false) due to transcript error');
          onRecordingStop(false);
          if (onTranscriptionError) {
            onTranscriptionError(errorMessage);
          }
        });

        // Transcription error listener - handles structured error objects with actionable flag
        const transcriptionErrorUnsubscribe = await listen('transcription-error', (event) => {
          console.log('transcription-error event received:', event);
          console.error('Transcription error received:', event.payload);

          let errorMessage: string;

          if (typeof event.payload === 'object' && event.payload !== null) {
            const payload = event.payload as { error: string, userMessage: string, actionable: boolean };
            errorMessage = payload.userMessage || payload.error;
          } else {
            errorMessage = String(event.payload);
          }

          Analytics.trackTranscriptionError(errorMessage);

          setTranscriptionErrors(prev => prev + 1);
          console.log('Calling onRecordingStop(false) due to transcription error');
          onRecordingStop(false);

          // For actionable errors (like model loading failures), the main page will handle showing the model selector
          // For regular errors, they are handled by useModalState global listener which shows a toast
          // We don't want to show a modal (via onTranscriptionError) AND a toast, so we skip the callback here
        });

        // Speech detected listener - for UX feedback when VAD detects speech
        const speechDetectedUnsubscribe = await listen('speech-detected', (event) => {
          console.log('speech-detected event received:', event);
          setSpeechDetected(true);
        });

        unsubscribes = [
          transcriptErrorUnsubscribe,
          transcriptionErrorUnsubscribe,
          speechDetectedUnsubscribe
        ];
        console.log('Recording event listeners set up successfully');
      } catch (error) {
        console.error('Failed to set up recording event listeners:', error);
      }
    };

    setupListeners();

    return () => {
      console.log('Cleaning up recording event listeners');
      unsubscribes.forEach(unsubscribe => {
        if (unsubscribe && typeof unsubscribe === 'function') {
          unsubscribe();
        }
      });
    };
  }, [onRecordingStop, onTranscriptionError]);

  return null;
};
