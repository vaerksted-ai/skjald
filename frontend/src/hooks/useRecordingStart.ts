import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useConfig } from '@/contexts/ConfigContext';
import { recordingService } from '@/services/recordingService';
import Analytics from '@/lib/analytics';
import { showRecordingNotification } from '@/lib/recordingNotification';
import { generateDefaultMeetingTitle } from '@/lib/utils';
import { toast } from 'sonner';

interface UseRecordingStartReturn {
  handleRecordingStart: () => Promise<void>;
  isAutoStarting: boolean;
}

/**
 * Session-recording lifecycle handoff (T10): the iOS notification-tap path
 * pre-writes an `intended` row via `record_from_ios_notification` and
 * threads its id + source ("ios-notification") back through the toggle so
 * the manual-start path can promote that same row rather than mint a
 * fresh `Manual`-source UUID. Handshake carriers:
 *
 *   - `start-recording-from-sidebar` event `detail`  (on-home direct path)
 *   - `sessionStorage`                                 (navigate-then-start path)
 *
 * Both are read here so either navigation shape survives the hop. Keys
 * are consumed (removed) after read to avoid leaking into an unrelated
 * subsequent start.
 */
const AUTO_START_EXISTING_ID_KEY = 'autoStartExistingMeetingId';
const AUTO_START_INTENT_SOURCE_KEY = 'autoStartIntentSource';

interface StartRecordingHandoff {
  existingMeetingId: string | null;
  intentSource: string | null;
}

function readHandoffFromSessionStorage(): StartRecordingHandoff {
  if (typeof window === 'undefined') {
    return { existingMeetingId: null, intentSource: null };
  }
  const existingMeetingId = sessionStorage.getItem(AUTO_START_EXISTING_ID_KEY);
  const intentSource = sessionStorage.getItem(AUTO_START_INTENT_SOURCE_KEY);
  // Consume immediately — a later, unrelated start must not inherit these.
  if (existingMeetingId) sessionStorage.removeItem(AUTO_START_EXISTING_ID_KEY);
  if (intentSource) sessionStorage.removeItem(AUTO_START_INTENT_SOURCE_KEY);
  return {
    existingMeetingId: existingMeetingId ?? null,
    intentSource: intentSource ?? null,
  };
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

  const { clearTranscripts, setMeetingTitle } = useTranscripts();
  const { setIsMeetingActive } = useSidebar();
  const { selectedDevices, transcriptModelConfig } = useConfig();
  const transcriptionProvider = transcriptModelConfig.provider;
  const isCloudTranscriptionProvider =
    transcriptionProvider === 'deepgram' ||
    transcriptionProvider === 'elevenLabs' ||
    transcriptionProvider === 'groq' ||
    transcriptionProvider === 'openai';

  // Generate meeting title with timestamp
  const generateMeetingTitle = useCallback(() => generateDefaultMeetingTitle(), []);

  // Check if the currently configured transcription provider is ready to use
  const checkTranscriptionReady = useCallback(async (): Promise<boolean> => {
    try {
      if (transcriptionProvider === 'parakeet') {
        await invoke('parakeet_init');
        return await invoke<boolean>('parakeet_has_available_models');
      }
      if (transcriptionProvider === 'localWhisper') {
        await invoke('whisper_init');
        return await invoke<boolean>('whisper_has_available_models');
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
    if (transcriptionProvider !== 'parakeet' && transcriptionProvider !== 'localWhisper') {
      return false; // Cloud providers never download a local model
    }
    try {
      const command = transcriptionProvider === 'parakeet'
        ? 'parakeet_get_available_models'
        : 'whisper_get_available_models';
      const models = await invoke<any[]>(command);
      const isDownloading = models.some(m =>
        m.status && (
          typeof m.status === 'object'
            ? 'Downloading' in m.status
            : m.status === 'Downloading'
        )
      );
      return isDownloading;
    } catch (error) {
      console.error('Failed to check model download status:', error);
      return false; // Default to not downloading (will show error + modal)
    }
  }, [transcriptionProvider]);

  // Message shown when the provider isn't ready and nothing is downloading
  const notReadyDescription = isCloudTranscriptionProvider
    ? 'Please add an API key for your transcription provider before recording.'
    : 'Please download a transcription model before recording.';

  // Handle manual recording start (from button click)
  const handleRecordingStart = useCallback(async () => {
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
        return;
      }

      console.log('Transcription provider ready - setting up meeting title and state');

      const randomTitle = generateMeetingTitle();
      setMeetingTitle(randomTitle);

      // Set STARTING status before initiating backend recording

      // Start the actual backend recording
      console.log('Starting backend recording with meeting:', randomTitle);
      await recordingService.startRecordingWithDevices(
        selectedDevices?.micDevice || null,
        selectedDevices?.systemDevice || null,
        randomTitle
      );
      console.log('Backend recording started successfully');

      // Update state after successful backend start
      // Note: RECORDING status will be set by RecordingStateContext event listener
      console.log('Setting isRecordingState to true');
      setIsRecording(true); // This will also update the sidebar via the useEffect
      clearTranscripts(); // Clear previous transcripts when starting new recording
      setIsMeetingActive(true);
      Analytics.trackButtonClick('start_recording', 'home_page');

      // Show recording notification if enabled
      await showRecordingNotification();
    } catch (error) {
      console.error('Failed to start recording:', error);
      setIsRecording(false); // Reset state on error
      Analytics.trackButtonClick('start_recording_error', 'home_page');
      // Re-throw so RecordingControls can handle device-specific errors
      throw error;
    }
  }, [generateMeetingTitle, setMeetingTitle, setIsRecording, clearTranscripts, setIsMeetingActive, checkTranscriptionReady, checkIfModelDownloading, notReadyDescription, transcriptionProvider, selectedDevices, showModal]);

  // Check for autoStartRecording flag and start recording automatically
  useEffect(() => {
    const checkAutoStartRecording = async () => {
      if (typeof window !== 'undefined') {
        const shouldAutoStart = sessionStorage.getItem('autoStartRecording');
        if (shouldAutoStart === 'true' && !isRecording && !isAutoStarting) {
          console.log('Auto-starting recording from navigation...');
          setIsAutoStarting(true);
          sessionStorage.removeItem('autoStartRecording'); // Clear the flag

          // Consume the T10 handoff (existing intent id + source) if the
          // sidebar toggle stashed it before navigating.
          const handoff = readHandoffFromSessionStorage();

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
            setIsAutoStarting(false);
            return;
          }

          // Start the actual backend recording
          try {
            // Generate meeting title
            const generatedMeetingTitle = generateMeetingTitle();

            // Set STARTING status before initiating backend recording

            console.log('Auto-starting backend recording with meeting:', generatedMeetingTitle);
            const result = await recordingService.startRecordingWithDevices(
              selectedDevices?.micDevice || null,
              selectedDevices?.systemDevice || null,
              generatedMeetingTitle,
              handoff.existingMeetingId,
              handoff.intentSource,
            );
            console.log('Auto-start backend recording result:', result);

            // Update UI state after successful backend start
            // Note: RECORDING status will be set by RecordingStateContext event listener
            setMeetingTitle(generatedMeetingTitle);
            setIsRecording(true);
            clearTranscripts();
            setIsMeetingActive(true);
            Analytics.trackButtonClick('start_recording', 'sidebar_auto');

            // Show recording notification if enabled
            await showRecordingNotification();
          } catch (error) {
            console.error('Failed to auto-start recording:', error);
            alert('Failed to start recording. Check console for details.');
            Analytics.trackButtonClick('start_recording_error', 'sidebar_auto');
          } finally {
            setIsAutoStarting(false);
          }
        }
      }
    };

    checkAutoStartRecording();
  }, [
    isRecording,
    isAutoStarting,
    selectedDevices,
    generateMeetingTitle,
    setMeetingTitle,
    setIsRecording,
    clearTranscripts,
    setIsMeetingActive,
    checkTranscriptionReady,
    checkIfModelDownloading,
    notReadyDescription,
    transcriptionProvider,
    showModal,
  ]);

  // Listen for direct recording trigger from sidebar when already on home page
  useEffect(() => {
    const handleDirectStart = async (event: Event) => {
      if (isRecording || isAutoStarting) {
        console.log('Recording already in progress, ignoring direct start event');
        return;
      }

      // T10 handoff: prefer the event's detail (fresh, same-tick from the
      // sidebar toggle) then fall back to sessionStorage (survived a
      // navigation). Both paths consume-on-read so a stale handoff can't
      // leak into an unrelated subsequent Record tap.
      const detail = (event as CustomEvent<{
        existingMeetingId?: string;
        intentSource?: string;
      } | undefined>).detail;
      const sessionHandoff = readHandoffFromSessionStorage();
      const existingMeetingId =
        detail?.existingMeetingId ?? sessionHandoff.existingMeetingId;
      const intentSource =
        detail?.intentSource ?? sessionHandoff.intentSource;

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
        setIsAutoStarting(false);
        return;
      }

      try {
        // Generate meeting title
        const generatedMeetingTitle = generateMeetingTitle();

        // Set STARTING status before initiating backend recording

        console.log('Starting backend recording with meeting:', generatedMeetingTitle);
        const result = await recordingService.startRecordingWithDevices(
          selectedDevices?.micDevice || null,
          selectedDevices?.systemDevice || null,
          generatedMeetingTitle,
          existingMeetingId ?? null,
          intentSource ?? null,
        );
        console.log('Backend recording result:', result);

        // Update UI state after successful backend start
        // Note: RECORDING status will be set by RecordingStateContext event listener
        setMeetingTitle(generatedMeetingTitle);
        setIsRecording(true);
        clearTranscripts();
        setIsMeetingActive(true);
        Analytics.trackButtonClick('start_recording', 'sidebar_direct');

        // Show recording notification if enabled
        await showRecordingNotification();
      } catch (error) {
        console.error('Failed to start recording from sidebar:', error);
        alert('Failed to start recording. Check console for details.');
        Analytics.trackButtonClick('start_recording_error', 'sidebar_direct');
      } finally {
        setIsAutoStarting(false);
      }
    };

    window.addEventListener('start-recording-from-sidebar', handleDirectStart as EventListener);

    return () => {
      window.removeEventListener('start-recording-from-sidebar', handleDirectStart as EventListener);
    };
  }, [
    isRecording,
    isAutoStarting,
    selectedDevices,
    generateMeetingTitle,
    setMeetingTitle,
    setIsRecording,
    clearTranscripts,
    setIsMeetingActive,
    checkTranscriptionReady,
    checkIfModelDownloading,
    notReadyDescription,
    transcriptionProvider,
    showModal,
  ]);

  return {
    handleRecordingStart,
    isAutoStarting,
  };
}
