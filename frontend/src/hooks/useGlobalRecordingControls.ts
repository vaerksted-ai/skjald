'use client';

import { useCallback, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { appDataDir } from '@tauri-apps/api/path';
import { usePathname, useRouter } from 'next/navigation';
import { RecordingStatus, useRecordingState } from '@/contexts/RecordingStateContext';
import Analytics from '@/lib/analytics';
import { recordingSession } from '@/lib/recordingSession';
import { consentService } from '@/services/consentService';
import { indexedDBService } from '@/services/indexedDBService';

// Once a stop has begun, until the meeting is saved (or the stop fails).
const STOP_FLOW_STATES = new Set<RecordingStatus>([
  RecordingStatus.STOPPING,
  RecordingStatus.PROCESSING_TRANSCRIPTS,
  RecordingStatus.SAVING,
]);

// Stop is reachable from the sidebar, the recording screen, a shortcut and the call-
// interruption sheet, each with its own copy of this hook. One `stop_recording` at a time.
let stopInFlight = false;

function extractErrorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object' && 'toString' in error) return error.toString();
  return '';
}

// Single implementation for pause/resume/stop, shared by every entry point (currently
// just the Sidebar footer) now that recording controls no longer live inline per-page.
export function useGlobalRecordingControls() {
  const { isRecording, isPaused, isStartingRecording, status, setStatus } = useRecordingState();
  const pathname = usePathname();
  const router = useRouter();

  const [isPausing, setIsPausing] = useState(false);
  const [isResuming, setIsResuming] = useState(false);
  const [isStoppingHere, setIsStoppingHere] = useState(false);
  // Stopping if this hook's own click is in flight, or a stop is under way anywhere else
  // (another copy of this hook, the tray, the meeting detector).
  const isStopping = isStoppingHere || STOP_FLOW_STATES.has(status);

  const pauseRecording = useCallback(async () => {
    if (!isRecording || isPaused || isPausing) return;
    setIsPausing(true);
    try {
      Analytics.trackButtonClick('pause_recording', 'sidebar');
      await invoke('pause_recording');
    } catch (error) {
      console.error('Failed to pause recording:', error);
      alert('Failed to pause recording. Please check the console for details.');
    } finally {
      setIsPausing(false);
    }
  }, [isRecording, isPaused, isPausing]);

  const resumeRecording = useCallback(async () => {
    if (!isRecording || !isPaused || isResuming) return;
    setIsResuming(true);
    try {
      Analytics.trackButtonClick('resume_recording', 'sidebar');
      await invoke('resume_recording');
    } catch (error) {
      console.error('Failed to resume recording:', error);
      alert('Failed to resume recording. Please check the console for details.');
    } finally {
      setIsResuming(false);
    }
  }, [isRecording, isPaused, isResuming]);

  // Post-stop work (saving the meeting, navigating to it) is done by useRecordingStop, which
  // registers this bridge for as long as the app is mounted.
  const finishStop = useCallback(
    (callApi: boolean) => {
      const bridge = (window as any).handleRecordingStop;
      if (typeof bridge === 'function') {
        bridge(callApi);
        return;
      }
      // Without it the stop would sit on "Saving" for ever.
      console.error('window.handleRecordingStop is not registered; cannot finish the stop');
      setStatus(RecordingStatus.IDLE);
    },
    [setStatus]
  );

  const performStop = useCallback(async () => {
    if (stopInFlight) {
      setIsStoppingHere(false);
      return;
    }
    stopInFlight = true;
    try {
      const dataDir = await appDataDir();
      const timestamp = new Date().toISOString().replace(/[:.]/g, '-');
      const savePath = `${dataDir}/recording-${timestamp}.wav`;
      await invoke('stop_recording', { args: { save_path: savePath } });
      Analytics.trackTranscriptionSuccess();
      finishStop(true);
    } catch (error) {
      console.error('Failed to stop recording:', error);
      if (extractErrorMessage(error).includes('No recording in progress')) {
        setStatus(RecordingStatus.IDLE);
        return;
      }
      finishStop(false);
    } finally {
      stopInFlight = false;
      setIsStoppingHere(false);
    }
  }, [finishStop, setStatus]);

  /**
   * Stops without saving and removes what was written ("Discard" on the announcement
   * card). What was held for consent is dropped first, and the take's consent state with it.
   * The folder path arrives with the recording-stopped event, which useRecordingStop
   * records in sessionStorage.
   */
  const discardRecording = useCallback(async () => {
    if (!isRecording || isStopping) return;
    setIsStoppingHere(true);
    try {
      if (recordingSession.get().heldForConsent) await consentService.discardHeld();
      recordingSession.reset();
      sessionStorage.removeItem('last_recording_folder_path');
      const dataDir = await appDataDir();
      const timestamp = new Date().toISOString().replace(/[:.]/g, '-');
      await invoke('stop_recording', { args: { save_path: `${dataDir}/recording-${timestamp}.wav` } });
      finishStop(false);
      // The crash-recovery copy of the transcript (IndexedDB) would otherwise offer to
      // "recover" the take the user just threw away.
      const recoveryId = sessionStorage.getItem('indexeddb_current_meeting_id');
      if (recoveryId) {
        await indexedDBService.deleteMeeting(recoveryId).catch((e) => console.warn('Failed to drop recovery copy:', e));
        sessionStorage.removeItem('indexeddb_current_meeting_id');
      }
      for (let i = 0; i < 40; i++) {
        const folderPath = sessionStorage.getItem('last_recording_folder_path');
        if (folderPath) {
          await invoke('api_discard_recording_folder', { folderPath });
          break;
        }
        await new Promise((r) => setTimeout(r, 100));
      }
    } catch (error) {
      console.error('Failed to discard recording:', error);
    } finally {
      setIsStoppingHere(false);
    }
  }, [isRecording, isStopping, finishStop]);

  // Stop before everyone has agreed (Live Activity, a shortcut): nothing has been kept, so
  // nothing is - the take is thrown away like a Discard.
  const stopRecording = useCallback(() => {
    if (!isRecording || isStopping || isStartingRecording) return;
    if (recordingSession.get().heldForConsent) {
      discardRecording();
      return;
    }
    Analytics.trackButtonClick('stop_recording', 'sidebar');
    setIsStoppingHere(true);
    // Say so straight away. The backend stop finishes transcribing whatever is still
    // queued, which can take a while on a long meeting, and until it answers nothing else
    // shows that the click registered (the timer keeps running), which invites a second
    // Stop from the tray.
    setStatus(RecordingStatus.STOPPING, 'Stopping recording...');
    // The recording screen (and its "Saving" state) lives at '/'.
    if (pathname !== '/') router.push('/');
    performStop();
  }, [isRecording, isStopping, isStartingRecording, pathname, router, performStop, setStatus, discardRecording]);

  return {
    discardRecording,
    isPaused,
    isPausing,
    isResuming,
    isStopping,
    isStartingRecording,
    pauseRecording,
    resumeRecording,
    stopRecording,
  };
}
