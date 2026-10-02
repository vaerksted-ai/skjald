'use client';

import { useState, useEffect, useRef } from 'react';
import { RecordingControls } from '@/components/RecordingControls';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { useConfig } from '@/contexts/ConfigContext';
import { StatusOverlays } from '@/app/_components/StatusOverlays';
import Analytics from '@/lib/analytics';
import { SettingsModals } from './_components/SettingsModal';
import { EmptyHomeView } from './_components/EmptyHomeView';
import { IosHomeTimeline } from '@/components/ios/home/IosHomeTimeline';
import { IosRecordingScreen } from '@/components/ios/recording/IosRecordingScreen';
import { DeskRecordingScreen } from '@/components/desk/DeskRecordingScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { useModalState } from '@/hooks/useModalState';
import { useRecordingStateSync } from '@/hooks/useRecordingStateSync';
import { useRecordingStart } from '@/hooks/useRecordingStart';
import { useRecordingStop } from '@/hooks/useRecordingStop';
import { recordingSessionService } from '@/services/recordingSessionService';
import { useTranscriptRecovery } from '@/hooks/useTranscriptRecovery';
import { useDraftNotes } from '@/hooks/useDraftNotes';
import { indexedDBService } from '@/services/indexedDBService';
import { useRouter } from 'next/navigation';

export default function Home() {
  // Local page state (not moved to contexts)
  const [isRecording, setIsRecordingState] = useState(false);

  const { transcriptModelConfig } = useConfig();
  const recordingState = useRecordingState();

  // Extract status from global state
  const { status } = recordingState;

  // Hooks
  const { hasMicrophone } = usePermissionCheck();
  const { meetings, setCurrentMeeting, setIsMeetingActive, refetchMeetings } = useSidebar();
  const isIOSPhone = useIsIOSPhone();
  const router = useRouter();

  // Captured once during the initial render, before any effect (including
  // useRecordingStart's below) can clear it.
  const [hadAutoStartFlag] = useState(
    () => typeof window !== 'undefined' && sessionStorage.getItem('autoStartRecording') === 'true'
  );

  // Desktop has no standalone dashboard anymore - the sidebar's meeting list is
  // home, so landing here idle with meetings already recorded just opens the
  // latest one. iOS keeps its own session list as the idle surface instead.
  useEffect(() => {
    const showIdle = status === RecordingStatus.IDLE || status === RecordingStatus.ERROR;
    const latestMeeting = meetings[0];
    if (
      showIdle &&
      !isIOSPhone &&
      latestMeeting &&
      !hadAutoStartFlag
    ) {
      setCurrentMeeting({ id: latestMeeting.id, title: latestMeeting.title });
      router.replace(`/meeting-details?id=${latestMeeting.id}`);
    }
  }, [status, isIOSPhone, meetings, hadAutoStartFlag, setCurrentMeeting, router]);

  const { modals, messages, showModal, hideModal } = useModalState(transcriptModelConfig);
  const { setIsRecordingDisabled } = useRecordingStateSync(isRecording, setIsRecordingState, setIsMeetingActive);
  // Return value unused: the sidebar footer is the sole start-recording entry point now,
  // but this hook's auto-start-on-navigation and start-from-sidebar-event listeners must stay mounted.
  useRecordingStart(isRecording, setIsRecordingState, showModal);

  // Draft notes editor (local-only state until the meeting is saved to SQLite)
  const draftNotes = useDraftNotes();

  // Get handleRecordingStop function (state comes from global context)
  const { handleRecordingStop } = useRecordingStop(
    setIsRecordingState,
    setIsRecordingDisabled,
    draftNotes.getDraftNotes
  );

  // Recovery hook
  const {
    recoverableMeetings,
    checkForRecoverableTranscripts,
    recoverMeeting,
    deleteRecoverableMeeting
  } = useTranscriptRecovery();

  useEffect(() => {
    // Track page view
    Analytics.trackPageView('home');
  }, []);

  // Startup recovery check
  useEffect(() => {
    const performStartupChecks = async () => {
      try {
        // Skip recovery check if currently recording or processing stop
        // This prevents the recovery dialog from showing when:
        if (recordingState.isRecording ||
          status === RecordingStatus.STOPPING ||
          status === RecordingStatus.PROCESSING_TRANSCRIPTS ||
          status === RecordingStatus.SAVING) {
          console.log('Skipping recovery check - recording in progress or processing');
          return;
        }

        // A Stop from the Live Activity is waiting to be saved: that take is not an orphan.
        // The effect runs again once the save has moved the status on.
        if (await recordingSessionService.peekPendingStop()) {
          console.log('Skipping recovery check - a stop is waiting to be saved');
          return;
        }

        // 1. Clean up old meetings (7+ days)
        try {
          await indexedDBService.deleteOldMeetings(7);
        } catch (error) {
          console.warn('⚠️ Failed to clean up old meetings:', error);
        }

        // 2. Clean up saved meetings (24+ hours after save)
        try {
          await indexedDBService.deleteSavedMeetings(24);
        } catch (error) {
          console.warn('⚠️ Failed to clean up saved meetings:', error);
        }

        // 3. Always check for recoverable meetings on startup
        // Don't skip based on sessionStorage - we need to check every time
        await checkForRecoverableTranscripts();
      } catch (error) {
        console.error('Failed to perform startup checks:', error);
      }
    };

    performStartupChecks();
  }, [checkForRecoverableTranscripts, recordingState.isRecording, status]);

  // A take the stop never finished saving (the app was suspended or closed first) is not an
  // error to report: save it quietly and go on to Processing, which transcribes whatever the
  // live transcriber did not reach. Nothing is asked and nothing is shown if it fails; the
  // take stays in IndexedDB and is tried again the next time Home opens.
  const recovering = useRef(false);
  useEffect(() => {
    if (recoverableMeetings.length === 0 || recovering.current) return;
    recovering.current = true;
    (async () => {
      let last: string | undefined;
      for (const m of recoverableMeetings) {
        try {
          const result = await recoverMeeting(m.meetingId);
          if (result.success && result.meetingId) last = result.meetingId;
        } catch (error) {
          // Nothing in it (no lines and no audio): there is nothing to keep.
          console.warn('Recovery skipped for', m.meetingId, error);
          if (error instanceof Error && /No transcripts found/.test(error.message)) {
            await deleteRecoverableMeeting(m.meetingId).catch(() => {});
          }
        }
      }
      if (last) {
        await refetchMeetings().catch(() => {});
        router.push(`/processing?id=${encodeURIComponent(last)}`);
      }
    })().finally(() => {
      recovering.current = false;
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recoverableMeetings]);

  // Blank homepage with recent meetings until a recording is actually underway;
  // ERROR is included so a failed start doesn't strand the user on an empty recording screen.
  const showIdleHomepage = status === RecordingStatus.IDLE || status === RecordingStatus.ERROR;
  const latestMeeting = meetings[0];

  return (
    <div className="flex flex-col h-screen bg-background">
      {/* All Modals supported*/}
      <SettingsModals
        modals={modals}
        messages={messages}
        onClose={hideModal}
      />
      <div className="flex flex-1 overflow-hidden">
        {showIdleHomepage ? (
          isIOSPhone ? (
            <IosHomeTimeline />
          ) : latestMeeting ? null : (
            <EmptyHomeView />
          )
        ) : isIOSPhone ? (
          <IosRecordingScreen />
        ) : (
          <DeskRecordingScreen />
        )}

        {/* Non-visual recording-session listeners (transcript errors, etc.) */}
        {(hasMicrophone || isRecording) &&
          status !== RecordingStatus.PROCESSING_TRANSCRIPTS &&
          status !== RecordingStatus.SAVING && (
            <RecordingControls
              onRecordingStop={(callApi = true) => handleRecordingStop(callApi)}
              onTranscriptionError={(message) => {
                showModal('errorAlert', message);
              }}
            />
          )}

        {/* Status Overlays - Processing and Saving */}
        {/* iPad/Mac: the recording screen says it is saving itself. */}
        {isIOSPhone && (
          <StatusOverlays
            isProcessing={status === RecordingStatus.PROCESSING_TRANSCRIPTS && !recordingState.isRecording}
            isSaving={status === RecordingStatus.SAVING}
            contentOffset="0"
          />
        )}
      </div>
    </div>
  );
}
