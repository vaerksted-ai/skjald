'use client';

import { useCallback, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { appDataDir } from '@tauri-apps/api/path';
import { usePathname, useRouter } from 'next/navigation';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import Analytics from '@/lib/analytics';
import { indexedDBService } from '@/services/indexedDBService';

// window.handleRecordingStop (see useRecordingStop.ts) is only registered while
// app/page.tsx is mounted. When Stop is triggered from another route, navigate home
// first and give it a moment to remount and re-register the bridge before invoking it.
const STOP_BRIDGE_REMOUNT_DELAY_MS = 300;

function extractErrorMessage(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object' && 'toString' in error) return error.toString();
  return '';
}

// Single implementation for pause/resume/stop, shared by every entry point (currently
// just the Sidebar footer) now that recording controls no longer live inline per-page.
export function useGlobalRecordingControls() {
  const { isRecording, isPaused, isStartingRecording } = useRecordingState();
  const pathname = usePathname();
  const router = useRouter();

  const [isPausing, setIsPausing] = useState(false);
  const [isResuming, setIsResuming] = useState(false);
  const [isStopping, setIsStopping] = useState(false);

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

  const performStop = useCallback(async () => {
    try {
      const dataDir = await appDataDir();
      const timestamp = new Date().toISOString().replace(/[:.]/g, '-');
      const savePath = `${dataDir}/recording-${timestamp}.wav`;
      await invoke('stop_recording', { args: { save_path: savePath } });
      Analytics.trackTranscriptionSuccess();
      (window as any).handleRecordingStop?.(true);
    } catch (error) {
      console.error('Failed to stop recording:', error);
      if (extractErrorMessage(error).includes('No recording in progress')) {
        return;
      }
      (window as any).handleRecordingStop?.(false);
    } finally {
      setIsStopping(false);
    }
  }, []);

  const stopRecording = useCallback(() => {
    if (!isRecording || isStopping || isStartingRecording) return;
    Analytics.trackButtonClick('stop_recording', 'sidebar');
    setIsStopping(true);
    if (pathname !== '/') {
      router.push('/');
      setTimeout(performStop, STOP_BRIDGE_REMOUNT_DELAY_MS);
    } else {
      performStop();
    }
  }, [isRecording, isStopping, isStartingRecording, pathname, router, performStop]);

  /**
   * Stops without saving and removes what was written ("Discard these 7
   * seconds" on the consent card). The folder path arrives with the
   * recording-stopped event, which useRecordingStop records in sessionStorage.
   */
  const discardRecording = useCallback(async () => {
    if (!isRecording || isStopping) return;
    setIsStopping(true);
    try {
      sessionStorage.removeItem('last_recording_folder_path');
      const dataDir = await appDataDir();
      const timestamp = new Date().toISOString().replace(/[:.]/g, '-');
      await invoke('stop_recording', { args: { save_path: `${dataDir}/recording-${timestamp}.wav` } });
      (window as any).handleRecordingStop?.(false);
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
      setIsStopping(false);
    }
  }, [isRecording, isStopping]);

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
