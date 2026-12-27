import { useState, useEffect, useCallback, useRef } from 'react';
import { useRouter } from 'next/navigation';
import { listen } from '@tauri-apps/api/event';
import { invoke as invokeTauri } from '@tauri-apps/api/core';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { storageService } from '@/services/storageService';
import { transcriptService } from '@/services/transcriptService';
import Analytics from '@/lib/analytics';
import { recordingSession } from '@/lib/recordingSession';
import { readExpectedSpeakerCount, writeExpectedSpeakerCount } from '@/lib/expectedSpeakerCount';
import { consentService } from '@/services/consentService';
import { createSingleFlight } from '@/lib/singleFlight';
import {
  applyPinnedSummaryLanguageToMeeting,
  detectAndCacheSummaryLanguage,
  detectTranscriptSummaryLanguage,
  readPinnedSummaryLanguageDefault,
} from '@/lib/summary-language-preferences';
import { resolveTakeSummaryLanguage } from '@/lib/takeLanguage';
import { closeInterruption } from '@/components/ios/recording/useRecordingSessionBridge';

type SummaryStatus = 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';

// Shared by every mounted useRecordingStop, of which there are two (the provider in the
// layout, and the home page). A stop is reported by several routes at once (the in-app
// button, the tray, a shortcut, the meeting detector), so the post-stop work must run once
// per recording no matter which instance or route asks, and `window.handleRecordingStop`
// must keep working when either instance unmounts.
const postStopGate = createSingleFlight<void>();

type StopHandlerRef = { current: (isCallApi: boolean) => Promise<void> };
const stopHandlerRefs = new Set<StopHandlerRef>();

interface UseRecordingStopReturn {
  handleRecordingStop: (callApi: boolean) => Promise<void>;
  isStopping: boolean;
  isProcessingTranscript: boolean;
  isSavingTranscript: boolean;
  summaryStatus: SummaryStatus;
  setIsStopping: (value: boolean) => void;
  savedMeetingId: string | null;
  savedMeetingFolderPath: string | null;
}

/**
 * Custom hook for managing recording stop lifecycle.
 * Handles the complex stop sequence: transcription wait → buffer flush → SQLite save → navigation.
 *
 * Features:
 * - Transcription completion polling (60s max, 500ms interval)
 * - Transcript buffer flush coordination
 * - SQLite meeting save with folder_path from sessionStorage
 * - Comprehensive analytics tracking (duration, word count, activation)
 * - Auto-navigation to meeting details
 * - Toast notifications for success/error
 * - Window exposure for Rust callbacks
 */
export function useRecordingStop(
  setIsRecording: (value: boolean) => void,
  setIsRecordingDisabled: (value: boolean) => void,
  getDraftNotes?: () => Promise<{ markdown?: string; summary_json?: any[] } | null>
): UseRecordingStopReturn {
  // USE global state instead
  const recordingState = useRecordingState();
  const [savedMeetingId, setSavedMeetingId] = useState<string | null>(null);
  const [savedMeetingFolderPath, setSavedMeetingFolderPath] = useState<string | null>(null);
  const {
    status,
    setStatus,
    isStopping,
    isProcessing: isProcessingTranscript,
    isSaving: isSavingTranscript
  } = recordingState;

  const {
    transcriptsRef,
    flushBuffer,
    clearTranscripts,
    meetingTitle,
    markMeetingAsSaved,
  } = useTranscripts();

  const {
    refetchMeetings,
    setCurrentMeeting,
    setMeetings,
    meetings,
    setIsMeetingActive,
  } = useSidebar();

  const router = useRouter();

  // Promise to track recording-stopped event data (fixes race condition with recording-stop-complete)
  const recordingStoppedDataRef = useRef<Promise<void> | null>(null);

  // Set up recording-stopped listener for meeting navigation
  useEffect(() => {
    let unlistenFn: (() => void) | undefined;

    const setupRecordingStoppedListener = async () => {
      try {
        console.log('Setting up recording-stopped listener for navigation...');
        unlistenFn = await listen<{
          message: string;
          folder_path?: string;
          meeting_name?: string;
          platform?: string;
          started_at?: string;
          ended_at?: string;
        }>('recording-stopped', async (event) => {
          // Create promise that resolves when sessionStorage is set (prevents race condition)
          recordingStoppedDataRef.current = (async () => {
            const { folder_path, meeting_name, platform, started_at, ended_at } = event.payload;

            // Store folder_path, meeting_name, platform, and recording times for later use in handleRecordingStop
            if (folder_path) {
              sessionStorage.setItem('last_recording_folder_path', folder_path);
            }
            if (meeting_name) {
              sessionStorage.setItem('last_recording_meeting_name', meeting_name);
            }
            if (platform) {
              sessionStorage.setItem('last_recording_platform', platform);
            }
            if (started_at) {
              sessionStorage.setItem('last_recording_started_at', started_at);
            }
            if (ended_at) {
              sessionStorage.setItem('last_recording_ended_at', ended_at);
            }
          })();

        });
        console.log('Recording stopped listener setup complete');
      } catch (error) {
        console.error('Failed to setup recording stopped listener:', error);
      }
    };

    setupRecordingStoppedListener();

    return () => {
      console.log('Cleaning up recording stopped listener...');
      if (unlistenFn) {
        unlistenFn();
      }
    };
  }, [router]);

  // The post-stop work itself. Not called directly: `handleRecordingStop` below makes sure
  // only one of these runs at a time.
  const runRecordingStop = useCallback(async (isCallApi: boolean) => {
    if (recordingStoppedDataRef.current) {
      await recordingStoppedDataRef.current;
    }

    // Stopped from outside the announcement card (tray, a shortcut) before everyone agreed:
    // nothing was kept, so nothing is saved - no meeting, no transcript, no recovery copy.
    if (recordingSession.get().heldForConsent) {
      await consentService.abandonHeldTake();
      clearTranscripts();
      setIsMeetingActive(false);
      setIsRecording(false);
      setIsRecordingDisabled(false);
      setStatus(RecordingStatus.IDLE);
      return;
    }

    // Set status to STOPPING immediately
    setStatus(RecordingStatus.STOPPING);
    setIsRecording(false);
    setIsRecordingDisabled(true);
    const stopStartTime = Date.now();

    try {
      console.log('Post-stop processing (new implementation)...', {
        stop_initiated_at: new Date(stopStartTime).toISOString(),
        current_transcript_count: transcriptsRef.current.length
      });

      // Note: stop_recording is already called by RecordingControls.stopRecordingAction
      // This function only handles post-stop processing (transcription wait, API call, navigation)
      console.log('Recording already stopped by RecordingControls, processing transcription...');

      // Wait for transcription to complete
      setStatus(RecordingStatus.PROCESSING_TRANSCRIPTS, 'Waiting for transcription...');
      console.log('Waiting for transcription to complete...');

      // The wait is a courtesy so late lines land in the saved transcript, not a requirement:
      // whatever is not transcribed by then is picked up on the Processing screen.
      const MAX_WAIT_TIME = 20000;
      const POLL_INTERVAL = 500; // Check every 500ms
      let elapsedTime = 0;
      let transcriptionComplete = false;

      // Listen for transcription-complete event
      const unlistenComplete = await listen('transcription-complete', () => {
        console.log('Received transcription-complete event');
        transcriptionComplete = true;
      });

      // Poll for transcription status
      // In the background the webview is frozen and the engine cannot run (iOS refuses GPU work),
      // so there is nothing to wait for: save now, transcribe the rest when the app is open.
      while (elapsedTime < MAX_WAIT_TIME && !transcriptionComplete && document.visibilityState !== 'hidden') {
        try {
          const status = await transcriptService.getTranscriptionStatus();
          console.log('Transcription status:', status);

          // Check if transcription is complete
          if (!status.is_processing && status.chunks_in_queue === 0) {
            console.log('Transcription complete - no active processing and no chunks in queue');
            transcriptionComplete = true;
            break;
          }

          // If no activity for more than 8 seconds and no chunks in queue, consider it done (increased from 5s to 8s)
          if (status.last_activity_ms > 8000 && status.chunks_in_queue === 0) {
            console.log('Transcription likely complete - no recent activity and empty queue');
            transcriptionComplete = true;
            break;
          }

          // Update user with current status
          if (status.chunks_in_queue > 0) {
            console.log(`Processing ${status.chunks_in_queue} remaining audio chunks...`);
            setStatus(RecordingStatus.PROCESSING_TRANSCRIPTS, `Processing ${status.chunks_in_queue} remaining chunks...`);
          }

          // Wait before next check
          await new Promise(resolve => setTimeout(resolve, POLL_INTERVAL));
          elapsedTime += POLL_INTERVAL;
        } catch (error) {
          console.error('Error checking transcription status:', error);
          break;
        }
      }

      // Clean up listener
      console.log('🧹 CLEANUP: Cleaning up transcription-complete listener');
      unlistenComplete();

      if (!transcriptionComplete && elapsedTime >= MAX_WAIT_TIME) {
        console.warn('⏰ Transcription wait timeout reached after', elapsedTime, 'ms');
      } else {
        console.log('✅ Transcription completed after', elapsedTime, 'ms');
        // Wait longer for any late transcript segments (increased from 1s to 4s)
        console.log('⏳ Waiting for late transcript segments...');
        await new Promise(resolve => setTimeout(resolve, 4000));
      }

      // Final buffer flush: process ALL remaining transcripts regardless of timing
      const flushStartTime = Date.now();
      console.log('🔄 Final buffer flush: forcing processing of any remaining transcripts...', {
        flush_started_at: new Date(flushStartTime).toISOString(),
        time_since_stop: flushStartTime - stopStartTime,
        current_transcript_count: transcriptsRef.current.length
      });
      setStatus(RecordingStatus.PROCESSING_TRANSCRIPTS, 'Flushing transcript buffer...');
      flushBuffer();
      const flushEndTime = Date.now();
      console.log('✅ Final buffer flush completed', {
        flush_duration: flushEndTime - flushStartTime,
        total_time_since_stop: flushEndTime - stopStartTime,
        final_transcript_count: transcriptsRef.current.length
      });

      // NOTE: Status remains PROCESSING_TRANSCRIPTS until we start saving

      // Wait a bit more to ensure all transcript state updates have been processed
      console.log('Waiting for transcript state updates to complete...');
      await new Promise(resolve => setTimeout(resolve, 500));

      // A recording leaves a folder path (from the recording-stopped event) and/or
      // transcripts behind. With neither there is nothing to save: this is a stop signal
      // arriving after another one already saved the meeting and cleared its state, and
      // saving it anyway would add an empty duplicate meeting.
      const hasSomethingToSave =
        !!sessionStorage.getItem('last_recording_folder_path') || transcriptsRef.current.length > 0;
      if (isCallApi && !hasSomethingToSave) {
        console.warn('Stop signal with nothing to save (already handled?) - not creating a meeting');
      }

      // Save to SQLite
      // NOTE: enabled to save COMPLETE transcripts after frontend receives all updates
      // This ensures user sees all transcripts streaming in before database save
      if (isCallApi && hasSomethingToSave) {

        setStatus(RecordingStatus.SAVING, 'Saving meeting to database...');

        // Get fresh transcript state (ALL transcripts including late ones)
        const freshTranscripts = [...transcriptsRef.current];

        // Get folder_path, meeting_name, platform, and recording times from recording-stopped event
        const folderPath = sessionStorage.getItem('last_recording_folder_path');
        const savedMeetingName = sessionStorage.getItem('last_recording_meeting_name');
        const savedPlatform = sessionStorage.getItem('last_recording_platform');
        const savedStartedAt = sessionStorage.getItem('last_recording_started_at');
        const savedEndedAt = sessionStorage.getItem('last_recording_ended_at');
        // How many people the person said were in the room; cleared with the rest once the take is saved.
        const expectedSpeakerCount = readExpectedSpeakerCount();

        console.log('💾 Saving COMPLETE transcripts to database...', {
          transcript_count: freshTranscripts.length,
          meeting_name: savedMeetingName || meetingTitle,
          folder_path: folderPath,
          sample_text: freshTranscripts.length > 0 ? freshTranscripts[0].text.substring(0, 50) + '...' : 'none',
          last_transcript: freshTranscripts.length > 0 ? freshTranscripts[freshTranscripts.length - 1].text.substring(0, 30) + '...' : 'none',
        });

        // The outcome language travels with the take (a cloud run needs it before any webview step).
        let takeSummaryLanguage: string | null = null;
        try {
          takeSummaryLanguage = await resolveTakeSummaryLanguage({
            pinned: readPinnedSummaryLanguageDefault(),
            transcriptTexts: freshTranscripts.map((t) => t.text),
            detect: async (texts) => (await detectTranscriptSummaryLanguage(texts)).language,
          });
        } catch (error) {
          console.warn('Could not resolve the summary language for the take; the model follows the transcript:', error);
        }

        try {
          const responseData = await storageService.saveMeeting(
            savedMeetingName || meetingTitle || 'New Meeting',  // PREFER savedMeetingName (backend source)
            freshTranscripts,
            folderPath,
            savedPlatform,
            savedStartedAt,
            savedEndedAt,
            takeSummaryLanguage,
            expectedSpeakerCount
          );

          const meetingId = responseData.meeting_id;
          if (!meetingId) {
            console.error('No meeting_id in response:', responseData);
            throw new Error('No meeting ID received from save operation');
          }

          setSavedMeetingId(meetingId);
          if (folderPath) {
            setSavedMeetingFolderPath(folderPath);
          }

          // Consent record, markers, typed notes and gaps from the v2 recording
          // screen. A failure here must not lose the saved meeting.
          // A stop while a call still holds the microphone (any stop path, not just the
          // interruption sheet's) still writes that call as a gap.
          if (recordingSession.get().interruptedAt !== null) closeInterruption();
          const extras = recordingSession.toExtras();
          if (extras) {
            try {
              await invokeTauri('api_save_recording_extras', { meetingId, extras });
            } catch (extrasError) {
              console.error('Failed to save recording notes/markers/consent:', extrasError);
            }
          }
          recordingSession.reset();

          // api_save_transcript already triggers diarization itself and waits
          // briefly for a terminal status before returning (see backend), so
          // this is now only a fallback for the one case it can't handle:
          // models weren't downloaded yet, so it never started a run at all.
          // Calling this unconditionally would race a second, redundant full
          // diarization pass once the backend's own run finishes.
          if (responseData.diarization_status === 'unavailable') {
            invokeTauri('start_diarization', { meetingId }).catch((err) => {
              console.warn('Failed to start diarization (non-fatal):', err);
            });
          }

          // Carry forward any notes typed into the draft editor during the
          // recording — there was no persisted meeting row to save them to
          // until now.
          if (getDraftNotes) {
            try {
              const draft = await getDraftNotes();
              if (draft && (draft.markdown?.trim() || (draft.summary_json && draft.summary_json.length > 0))) {
                await invokeTauri('api_save_meeting_summary', { meetingId, summary: draft });
                console.log('✅ Saved draft notes for meeting:', meetingId);
              }
            } catch (error) {
              console.warn('Failed to save draft notes for meeting:', error);
            }
          }

          let shouldDetectSummaryLanguage = false;
          try {
            shouldDetectSummaryLanguage = !(await applyPinnedSummaryLanguageToMeeting(meetingId));
          } catch (error) {
            console.warn('Failed to apply pinned summary language preference for new meeting:', error);
          }

          if (shouldDetectSummaryLanguage) {
            try {
              await detectAndCacheSummaryLanguage(
                meetingId,
                freshTranscripts.map(t => t.text)
              );
            } catch (error) {
              console.warn('Failed to detect summary language for new meeting:', error);
            }
          }

          console.log('✅ Successfully saved COMPLETE meeting with ID:', meetingId);
          console.log('   Transcripts:', freshTranscripts.length);
          console.log('   folder_path:', folderPath);

          // Mark meeting as saved in IndexedDB (for recovery system)
          await markMeetingAsSaved();

          // Clean up session storage
          sessionStorage.removeItem('last_recording_folder_path');
          sessionStorage.removeItem('last_recording_meeting_name');
          sessionStorage.removeItem('last_recording_started_at');
          sessionStorage.removeItem('last_recording_ended_at');
          // The next take starts at auto unless the person picks a number again.
          writeExpectedSpeakerCount(null);
          sessionStorage.removeItem('last_recording_platform');
          // Clean up IndexedDB meeting ID (redundant with markMeetingAsSaved cleanup, but ensures cleanup)
          sessionStorage.removeItem('indexeddb_current_meeting_id');

          // Refetch meetings and set current meeting
          await refetchMeetings();

          try {
            const meetingData = await storageService.getMeeting(meetingId);
            if (meetingData) {
              setCurrentMeeting({
                id: meetingId,
                title: meetingData.title
              });
              console.log('✅ Current meeting set:', meetingData.title);
            }
          } catch (error) {
            console.warn('Could not fetch meeting details, using ID only:', error);
            setCurrentMeeting({ id: meetingId, title: savedMeetingName || meetingTitle || 'New Meeting' });
          }

          // Mark as completed
          setStatus(RecordingStatus.COMPLETED);

          // Straight to Processing on every device: it writes the outcome and
          // reports progress (or, when the transcriber stopped early, says what is
          // missing); no toast, no detour through the session page.
          router.push(`/processing?id=${meetingId}`);
          clearTranscripts();
          setStatus(RecordingStatus.IDLE);
          // Track meeting completion analytics
          try {
            // Calculate meeting duration from transcript timestamps
            let durationSeconds = 0;
            if (freshTranscripts.length > 0 && freshTranscripts[0].audio_start_time !== undefined) {
              // Use audio_end_time of last transcript if available
              const lastTranscript = freshTranscripts[freshTranscripts.length - 1];
              durationSeconds = lastTranscript.audio_end_time || lastTranscript.audio_start_time || 0;
            }

            // Calculate word count
            const transcriptWordCount = freshTranscripts
              .map(t => t.text.split(/\s+/).length)
              .reduce((a, b) => a + b, 0);

            // Calculate words per minute
            const wordsPerMinute = durationSeconds > 0 ? transcriptWordCount / (durationSeconds / 60) : 0;

            // Get meetings count today
            const meetingsToday = await Analytics.getMeetingsCountToday();

            // Track meeting completed
            await Analytics.trackMeetingCompleted(meetingId, {
              duration_seconds: durationSeconds,
              transcript_segments: freshTranscripts.length,
              transcript_word_count: transcriptWordCount,
              words_per_minute: wordsPerMinute,
              meetings_today: meetingsToday
            });

            // Update meeting count in analytics.json
            await Analytics.updateMeetingCount();

            // Check for activation (first meeting)
            const { Store } = await import('@tauri-apps/plugin-store');
            const store = await Store.load('analytics.json');
            const totalMeetings = await store.get<number>('total_meetings');

            if (totalMeetings === 1) {
              const daysSinceInstall = await Analytics.calculateDaysSince('first_launch_date');
              await Analytics.track('user_activated', {
                meetings_count: '1',
                days_since_install: daysSinceInstall?.toString() || 'null',
                first_meeting_duration_seconds: durationSeconds.toString()
              });
            }
          } catch (analyticsError) {
            console.error('Failed to track meeting completion analytics:', analyticsError);
            // Don't block user flow on analytics errors
          }

        } catch (saveError) {
          // Not shown to the person: the take is still in IndexedDB and on disk, and the
          // recovery pass saves it the next time Home is open and goes on to Processing.
          console.error('Failed to save meeting to database, left for recovery:', saveError);
          setIsMeetingActive(false);
          setIsRecordingDisabled(false);
          setStatus(RecordingStatus.IDLE);
          return;
        }
      } else {
        // No save needed, go back to IDLE
        recordingSession.reset();
        setStatus(RecordingStatus.IDLE);
      }

      setIsMeetingActive(false);
      // isRecording already set to false at function start
      setIsRecordingDisabled(false);
    } catch (error) {
      console.error('Error in handleRecordingStop:', error);
      setStatus(RecordingStatus.IDLE);
      // isRecording already set to false at function start
      setIsRecordingDisabled(false);
    }
  }, [
    setIsRecording,
    setIsRecordingDisabled,
    setStatus,
    transcriptsRef,
    flushBuffer,
    clearTranscripts,
    meetingTitle,
    markMeetingAsSaved,
    refetchMeetings,
    setCurrentMeeting,
    setMeetings,
    meetings,
    setIsMeetingActive,
    router,
    getDraftNotes,
  ]);

  // The only entry point. If a post-stop run is already under way (from any instance) the
  // caller joins it instead of starting a second one, which would save a second meeting.
  const handleRecordingStop = useCallback(
    (isCallApi: boolean): Promise<void> => postStopGate(() => runRecordingStop(isCallApi)),
    [runRecordingStop]
  );

  // Expose handleRecordingStop to window for Rust callbacks and the global recording
  // controls. Instances register in a shared set, so one unmounting (the home page, on
  // every navigation) doesn't take the bridge away from the one that is still mounted.
  const handleRecordingStopRef = useRef(handleRecordingStop);
  useEffect(() => {
    handleRecordingStopRef.current = handleRecordingStop;
  });

  useEffect(() => {
    stopHandlerRefs.add(handleRecordingStopRef);
    (window as any).handleRecordingStop = (callApi: boolean = true) => {
      const latest = Array.from(stopHandlerRefs).pop();
      return latest?.current(callApi);
    };

    return () => {
      stopHandlerRefs.delete(handleRecordingStopRef);
      if (stopHandlerRefs.size === 0) {
        delete (window as any).handleRecordingStop;
      }
    };
  }, []);

  // Derive summaryStatus from RecordingStatus for backward compatibility
  const summaryStatus: SummaryStatus = status === RecordingStatus.PROCESSING_TRANSCRIPTS ? 'processing' : 'idle';

  return {
    handleRecordingStop,
    isStopping,
    isProcessingTranscript,
    isSavingTranscript,
    summaryStatus,
    setIsStopping: (value: boolean) => {
      setStatus(value ? RecordingStatus.STOPPING : RecordingStatus.IDLE);
    },
    savedMeetingId,
    savedMeetingFolderPath,
  };
}
