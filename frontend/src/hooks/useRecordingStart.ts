import { useState, useEffect, useCallback, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useConfig } from '@/contexts/ConfigContext';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { recordingService } from '@/services/recordingService';
import Analytics from '@/lib/analytics';
import { generateDefaultMeetingTitle } from '@/lib/utils';
import { fetchUpcomingEvents } from '@/services/calendarEvents';
import { nextRecordingTarget, pickEventForNow, recordingStartOptions, targetFromEvent, type RecordingStartOptions } from '@/lib/reminderRecordTarget';
import { recordingSession } from '@/lib/recordingSession';
import {
  getProviderCommands,
  hasDownloadingModel,
  type ModelWithStatus,
} from '@/lib/transcription-model-readiness';
import { toast } from 'sonner';
import { HOME_ACTIVATED_EVENT } from '@/lib/homeEvents';

const TRANSCRIPTION_RUNTIME_START_ERROR_CODE = 'TRANSCRIPTION_RUNTIME_INITIALIZATION_FAILED';
const TRANSCRIPTION_RUNTIME_USER_MESSAGE = 'Speech recognition could not initialize. Restart Skjald. If the problem continues, repair or reinstall the app.';

const isTranscriptionRuntimeStartError = (error: unknown) =>
  String(error) === TRANSCRIPTION_RUNTIME_START_ERROR_CODE;

interface UseRecordingStartReturn {
  handleRecordingStart: () => Promise<void>;
  isAutoStarting: boolean;
}

interface TranscriptConfig {
  provider?: string;
}

/**
 * Custom hook for managing recording start lifecycle.
 * Handles both manual start (button click) and auto-start (from sidebar navigation).
 *
 * Features:
 * - Meeting title generation (format: Meeting - MMM D, HH:MM)
 * - Transcript clearing on start
 * - Analytics tracking
 * - Recording notification display
 * - Auto-start from sidebar via sessionStorage flag
 */
export function useRecordingStart(
  isRecording: boolean,
  setIsRecording: (value: boolean) => void,
  showModal?: (name: 'modelSelector', message?: string) => void
): UseRecordingStartReturn {
  const [isAutoStarting, setIsAutoStarting] = useState(false);

  // Synchronous latch: a rapid double-click re-enters handleRecordingStart
  // before any state update lands, so an async/state guard can't stop it.
  const isStartingRef = useRef(false);

  const { clearTranscripts, setMeetingTitle } = useTranscripts();
  const { setIsMeetingActive } = useSidebar();
  const { selectedDevices, transcriptModelConfig, isRecordingConfigLoaded } = useConfig();
  const { setStatus } = useRecordingState();
  const transcriptionProvider = transcriptModelConfig.provider;
  const isCloudTranscriptionProvider =
    transcriptionProvider === 'deepgram' ||
    transcriptionProvider === 'elevenLabs' ||
    transcriptionProvider === 'groq' ||
    transcriptionProvider === 'openai';

  // Generate meeting title with timestamp
  const generateMeetingTitle = useCallback(() => generateDefaultMeetingTitle(), []);

  // A Record that came from a calendar event (a reminder, the Home "Today" row) left that event
  // behind: the take is titled after it, linked to it, and its attendees start the consent list.
  // Taken once, here, because the start may run after a navigation or the app finishing launching.
  // Must run before the STARTING status, which begins the take (`recordingSession.begin`).
  // A Record pressed by hand has no event: the one on the calendar right now is linked instead (its
  // attendees name the speakers), but the take keeps its own title.
  const resolveStart = useCallback(async (): Promise<RecordingStartOptions> => {
    const fallbackTitle = generateMeetingTitle();
    let target = nextRecordingTarget.take();
    if (!target) {
      try {
        const events = await Promise.race([
          fetchUpcomingEvents(8),
          new Promise<never[]>((resolve) => setTimeout(() => resolve([]), 1500)),
        ]);
        const event = pickEventForNow(events);
        if (event) target = { ...targetFromEvent(event), title: fallbackTitle };
      } catch {
        /* no calendar: an unlinked take */
      }
    }
    const options = recordingStartOptions(target, fallbackTitle);
    recordingSession.setCalendarEvent(options.calendarEvent, options.attendees);
    return options;
  }, [generateMeetingTitle]);

  // The backend started: it keeps the link until the take is saved as a meeting.
  const rememberCalendarEvent = useCallback((options: RecordingStartOptions) => {
    if (!options.calendarEvent) return;
    invoke('recording_set_calendar_event', {
      ...options.calendarEvent,
      attendees: options.attendees,
    }).catch((error) =>
      console.warn('[recording] could not remember the calendar event:', error),
    );
  }, []);

  // Check if the currently configured transcription provider is ready to use
  const checkTranscriptionReady = useCallback(async (): Promise<boolean> => {
    try {
      // The Danish model is local but not in the Whisper/Parakeet command tables: ready once its files are there.
      if (transcriptionProvider === 'hviske') {
        return (await invoke<{ installed: boolean }>('hviske_status')).installed;
      }
      const commands = getProviderCommands(transcriptionProvider);
      if (commands) {
        await invoke(commands.initialize);
        return await invoke<boolean>(commands.hasAvailableModels);
      }
      // Cloud providers (Deepgram, ElevenLabs, Groq, OpenAI) don't need a local
      // model download - they're ready as soon as an API key is configured.
      return !!transcriptModelConfig.apiKey?.trim();
    } catch (error) {
      console.error(`Failed to check ${transcriptionProvider} status:`, error);
      return false;
    }
  }, [transcriptionProvider, transcriptModelConfig.apiKey]);

  // Check if the currently configured local model is downloading
  const checkIfModelDownloading = useCallback(async (): Promise<boolean> => {
    const commands = getProviderCommands(transcriptionProvider);
    if (!commands) {
      return false; // Cloud providers never download a local model
    }
    try {
      const models = await invoke<ModelWithStatus[]>(commands.getAvailableModels);
      return hasDownloadingModel(models);
    } catch (error) {
      console.error('Failed to check model download status:', error);
      return false; // Default to not downloading (will show error + modal)
    }
  }, [transcriptionProvider]);

  // Message shown when the provider isn't ready and nothing is downloading
  const notReadyDescription = isCloudTranscriptionProvider
    ? 'Please add an API key for your transcription provider before recording.'
    : transcriptionProvider === 'hviske'
      ? 'The Danish model files are missing from this device. Pick Standard or Large in Settings > Models.'
      : 'Please download a transcription model before recording.';

  // Handle manual recording start (from button click)
  const handleRecordingStart = useCallback(async () => {
    if (isStartingRef.current) {
      console.log('handleRecordingStart ignored - start already in progress');
      return;
    }
    isStartingRef.current = true;
    try {
      console.log(`handleRecordingStart called - checking ${transcriptionProvider} status`);

      // Check if the configured transcription provider is ready before starting
      const transcriptionReady = await checkTranscriptionReady();
      if (!transcriptionReady) {
        const isDownloading = await checkIfModelDownloading();
        if (isDownloading) {
          toast.info('Model download in progress', {
            description: 'Please wait for the transcription model to finish downloading before recording.',
            duration: 5000,
          });
          Analytics.trackButtonClick('start_recording_blocked_downloading', 'home_page');
        } else {
          toast.error('Transcription model not ready', {
            description: notReadyDescription,
            duration: 5000,
          });
          showModal?.('modelSelector', 'Transcription model setup required');
          Analytics.trackButtonClick('start_recording_blocked_missing', 'home_page');
        }
        setStatus(RecordingStatus.IDLE);
        return;
      }

      console.log('Transcription provider ready - setting up meeting title and state');

      const startOptions = await resolveStart();
      const randomTitle = startOptions.title;
      setMeetingTitle(randomTitle);

      // Set STARTING status before initiating backend recording
      setStatus(RecordingStatus.STARTING, 'Initializing recording...');

      // Start the actual backend recording
      console.log('Starting backend recording with meeting:', randomTitle);
      await recordingService.startRecordingWithDevices(
        selectedDevices?.micDevice || null,
        selectedDevices?.systemDevice || null,
        randomTitle
      );
      console.log('Backend recording started successfully');
      rememberCalendarEvent(startOptions);

      // Update state after successful backend start
      // Note: RECORDING status will be set by RecordingStateContext event listener
      console.log('Setting isRecordingState to true');
      setIsRecording(true); // This will also update the sidebar via the useEffect
      clearTranscripts(); // Clear previous transcripts when starting new recording
      setIsMeetingActive(true);
      Analytics.trackButtonClick('start_recording', 'home_page');
    } catch (error) {
      console.error('Failed to start recording:', error);
      const errorMsg = error instanceof Error ? error.message : String(error);

      // A racing second start that lost to a live recording must not clobber
      // the running recording's state. The winning start is live, so reflect
      // RECORDING here — leaving STARTING latched would keep the Stop button
      // disabled forever, since it's gated on isStartingRecording.
      if (errorMsg.includes('already in progress')) {
        console.warn('Start rejected because recording is already active - leaving live recording state untouched');
        setStatus(RecordingStatus.RECORDING);
        Analytics.trackButtonClick('start_recording_error', 'home_page');
        return;
      }

      const isRuntimeError = isTranscriptionRuntimeStartError(error);
      if (errorMsg.includes('Recording start timed out')) {
        toast.error('Recording start timed out — please try again');
      }

      setStatus(RecordingStatus.ERROR, isRuntimeError
        ? TRANSCRIPTION_RUNTIME_USER_MESSAGE
        : errorMsg);
      setIsRecording(false); // Reset state on error
      Analytics.trackButtonClick('start_recording_error', 'home_page');
      if (isRuntimeError) return;
      // Re-throw so RecordingControls can handle device-specific errors
      throw error;
    } finally {
      isStartingRef.current = false;
    }
  }, [resolveStart, rememberCalendarEvent, setMeetingTitle, setIsRecording, clearTranscripts, setIsMeetingActive, checkTranscriptionReady, checkIfModelDownloading, notReadyDescription, transcriptionProvider, selectedDevices, showModal, setStatus]);

  // Home stays mounted under the screens pushed over it (IosPageTransition), so arriving back
  // on it does not re-run mount effects; the shell announces it instead.
  const [homeActivations, setHomeActivations] = useState(0);
  useEffect(() => {
    const onActivated = () => setHomeActivations((n) => n + 1);
    window.addEventListener(HOME_ACTIVATED_EVENT, onActivated);
    return () => window.removeEventListener(HOME_ACTIVATED_EVENT, onActivated);
  }, []);

  // Check for autoStartRecording flag and start recording automatically
  useEffect(() => {
    const checkAutoStartRecording = async () => {
      // A start that comes with the app launch (tray) mounts before the saved provider and
      // devices are read; leave the flag in place and try again once they are.
      if (!isRecordingConfigLoaded) return;
      if (typeof window !== 'undefined') {
        const shouldAutoStart = sessionStorage.getItem('autoStartRecording');
        if (shouldAutoStart === 'true' && !isRecording && !isAutoStarting) {
          console.log('Auto-starting recording from navigation...');
          setIsAutoStarting(true);
          sessionStorage.removeItem('autoStartRecording'); // Clear the flag

          // Check if the configured transcription provider is ready before starting
          const transcriptionReady = await checkTranscriptionReady();
          if (!transcriptionReady) {
            const isDownloading = await checkIfModelDownloading();
            if (isDownloading) {
              toast.info('Model download in progress', {
                description: 'Please wait for the transcription model to finish downloading before recording.',
                duration: 5000,
              });
              Analytics.trackButtonClick('start_recording_blocked_downloading', 'sidebar_auto');
            } else {
              toast.error('Transcription model not ready', {
                description: notReadyDescription,
                duration: 5000,
              });
              showModal?.('modelSelector', 'Transcription model setup required');
              Analytics.trackButtonClick('start_recording_blocked_missing', 'sidebar_auto');
            }
            setStatus(RecordingStatus.IDLE);
            setIsAutoStarting(false);
            return;
          }

          // Start the actual backend recording
          try {
            // Meeting title (the calendar event's, if Record came from one)
            const startOptions = await resolveStart();
            const generatedMeetingTitle = startOptions.title;

            // Set STARTING status before initiating backend recording
            setStatus(RecordingStatus.STARTING, 'Initializing recording...');

            console.log('Auto-starting backend recording with meeting:', generatedMeetingTitle);
            const result = await recordingService.startRecordingWithDevices(
              selectedDevices?.micDevice || null,
              selectedDevices?.systemDevice || null,
              generatedMeetingTitle
            );
            console.log('Auto-start backend recording result:', result);
            rememberCalendarEvent(startOptions);

            // Update UI state after successful backend start
            // Note: RECORDING status will be set by RecordingStateContext event listener
            setMeetingTitle(generatedMeetingTitle);
            setIsRecording(true);
            clearTranscripts();
            setIsMeetingActive(true);
            Analytics.trackButtonClick('start_recording', 'sidebar_auto');
          } catch (error) {
            console.error('Failed to auto-start recording:', error);
            const errorMsg = error instanceof Error ? error.message : String(error);
            if (errorMsg.includes('already in progress')) {
              // Benign race — another start won and is live; skip ERROR/alert.
              setStatus(RecordingStatus.RECORDING);
            } else {
              const isRuntimeError = isTranscriptionRuntimeStartError(error);
              setStatus(RecordingStatus.ERROR, isRuntimeError
                ? TRANSCRIPTION_RUNTIME_USER_MESSAGE
                : errorMsg);
              if (!isRuntimeError) {
                alert(`Failed to start recording.\n\n${errorMsg}`);
              }
            }
            Analytics.trackButtonClick('start_recording_error', 'sidebar_auto');
          } finally {
            setIsAutoStarting(false);
          }
        }
      }
    };

    checkAutoStartRecording();
  }, [
    homeActivations,
    isRecording,
    isAutoStarting,
    isRecordingConfigLoaded,
    selectedDevices,
    resolveStart,
    rememberCalendarEvent,
    setMeetingTitle,
    setIsRecording,
    clearTranscripts,
    setIsMeetingActive,
    checkTranscriptionReady,
    checkIfModelDownloading,
    notReadyDescription,
    transcriptionProvider,
    showModal,
    setStatus,
  ]);

  // Listen for direct recording trigger from sidebar when already on home page
  useEffect(() => {
    const handleDirectStart = async () => {
      if (isRecording || isAutoStarting) {
        console.log('Recording already in progress, ignoring direct start event');
        return;
      }

      console.log(`Direct start from sidebar - checking ${transcriptionProvider} status`);
      setIsAutoStarting(true);

      // Check if the configured transcription provider is ready before starting
      const transcriptionReady = await checkTranscriptionReady();
      if (!transcriptionReady) {
        const isDownloading = await checkIfModelDownloading();
        if (isDownloading) {
          toast.info('Model download in progress', {
            description: 'Please wait for the transcription model to finish downloading before recording.',
            duration: 5000,
          });
          Analytics.trackButtonClick('start_recording_blocked_downloading', 'sidebar_direct');
        } else {
          toast.error('Transcription model not ready', {
            description: notReadyDescription,
            duration: 5000,
          });
          showModal?.('modelSelector', 'Transcription model setup required');
          Analytics.trackButtonClick('start_recording_blocked_missing', 'sidebar_direct');
        }
        setStatus(RecordingStatus.IDLE);
        setIsAutoStarting(false);
        return;
      }

      try {
        // Meeting title (the calendar event's, if Record came from one)
        const startOptions = await resolveStart();
        const generatedMeetingTitle = startOptions.title;

        // Set STARTING status before initiating backend recording
        setStatus(RecordingStatus.STARTING, 'Initializing recording...');

        console.log('Starting backend recording with meeting:', generatedMeetingTitle);
        const result = await recordingService.startRecordingWithDevices(
          selectedDevices?.micDevice || null,
          selectedDevices?.systemDevice || null,
          generatedMeetingTitle
        );
        console.log('Backend recording result:', result);
        rememberCalendarEvent(startOptions);

        // Update UI state after successful backend start
        // Note: RECORDING status will be set by RecordingStateContext event listener
        setMeetingTitle(generatedMeetingTitle);
        setIsRecording(true);
        clearTranscripts();
        setIsMeetingActive(true);
        Analytics.trackButtonClick('start_recording', 'sidebar_direct');
      } catch (error) {
        console.error('Failed to start recording from sidebar:', error);
        const errorMsg = error instanceof Error ? error.message : String(error);
        if (errorMsg.includes('already in progress')) {
          // Benign race — another start won and is live; skip ERROR/alert.
          setStatus(RecordingStatus.RECORDING);
        } else {
          const isRuntimeError = isTranscriptionRuntimeStartError(error);
          setStatus(RecordingStatus.ERROR, isRuntimeError
            ? TRANSCRIPTION_RUNTIME_USER_MESSAGE
            : errorMsg);
          if (!isRuntimeError) {
            alert(`Failed to start recording.\n\n${errorMsg}`);
          }
        }
        Analytics.trackButtonClick('start_recording_error', 'sidebar_direct');
      } finally {
        setIsAutoStarting(false);
      }
    };

    window.addEventListener('start-recording-from-sidebar', handleDirectStart);

    return () => {
      window.removeEventListener('start-recording-from-sidebar', handleDirectStart);
    };
  }, [
    isRecording,
    isAutoStarting,
    selectedDevices,
    resolveStart,
    rememberCalendarEvent,
    setMeetingTitle,
    setIsRecording,
    clearTranscripts,
    setIsMeetingActive,
    checkTranscriptionReady,
    checkIfModelDownloading,
    notReadyDescription,
    transcriptionProvider,
    showModal,
    setStatus,
  ]);

  return {
    handleRecordingStart,
    isAutoStarting,
  };
}
