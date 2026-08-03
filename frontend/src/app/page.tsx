'use client';

import { useState, useEffect, useRef } from 'react';
import { motion } from 'framer-motion';
import { invoke } from '@tauri-apps/api/core';
import { RecordingControls } from '@/components/RecordingControls';
import { TranscriptionLanguageSelector } from '@/components/TranscriptionLanguageSelector';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { StatusOverlays } from '@/app/_components/StatusOverlays';
import Analytics from '@/lib/analytics';
import { SettingsModals } from './_components/SettingsModal';
import { TranscriptPanel } from './_components/TranscriptPanel';
import { HomeIdleView } from './_components/HomeIdleView';
import { SummaryPanel } from '@/components/MeetingDetails/SummaryPanel';
import { MeetingOptionsMenu } from '@/components/MeetingDetails/MeetingOptionsMenu';
import { ModelConfig } from '@/components/ModelSettingsModal';
import { useModalState } from '@/hooks/useModalState';
import { useRecordingStateSync } from '@/hooks/useRecordingStateSync';
import { useRecordingStart } from '@/hooks/useRecordingStart';
import { useRecordingStop } from '@/hooks/useRecordingStop';
import { useTranscriptRecovery } from '@/hooks/useTranscriptRecovery';
import { useDraftNotes } from '@/hooks/useDraftNotes';
import { useTemplates } from '@/hooks/meeting-details/useTemplates';
import { TranscriptRecovery } from '@/components/TranscriptRecovery';
import { indexedDBService } from '@/services/indexedDBService';
import { toast } from 'sonner';
import { useRouter } from 'next/navigation';

export default function Home() {
  // Local page state (not moved to contexts)
  const [isRecording, setIsRecordingState] = useState(false);
  const [barHeights, setBarHeights] = useState(['58%', '76%', '58%']);
  const [showRecoveryDialog, setShowRecoveryDialog] = useState(false);
  const [showTranscript, setShowTranscript] = useState(true);
  const recordingStartRef = useRef<string>(new Date().toISOString());

  // Use contexts for state management
  const { meetingTitle, setMeetingTitle, transcripts, copyTranscript } = useTranscripts();
  const { transcriptModelConfig, selectedDevices, modelConfig, setModelConfig } = useConfig();
  const recordingState = useRecordingState();

  // Extract status from global state
  const { status, isStopping, isProcessing, isSaving } = recordingState;

  // Hooks
  const { hasMicrophone } = usePermissionCheck();
  const { setIsMeetingActive, isCollapsed: sidebarCollapsed, refetchMeetings } = useSidebar();
  const { modals, messages, showModal, hideModal } = useModalState(transcriptModelConfig);
  const { isRecordingDisabled, setIsRecordingDisabled } = useRecordingStateSync(isRecording, setIsRecordingState, setIsMeetingActive);
  const { handleRecordingStart } = useRecordingStart(isRecording, setIsRecordingState, showModal);

  // Draft notes editor (local-only state until the meeting is saved to SQLite)
  const draftNotes = useDraftNotes();
  const templates = useTemplates();

  // Get handleRecordingStop function and setIsStopping (state comes from global context)
  const { handleRecordingStop, setIsStopping, savedMeetingId, savedMeetingFolderPath } = useRecordingStop(
    setIsRecordingState,
    setIsRecordingDisabled,
    draftNotes.getDraftNotes
  );

  // Recovery hook
  const {
    recoverableMeetings,
    isLoading: isLoadingRecovery,
    isRecovering,
    checkForRecoverableTranscripts,
    recoverMeeting,
    loadMeetingTranscripts,
    deleteRecoverableMeeting
  } = useTranscriptRecovery();

  const router = useRouter();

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

  // Watch for recoverable meetings changes and show dialog once per session
  useEffect(() => {
    // Only show dialog if we have meetings and haven't shown it yet this session
    if (recoverableMeetings.length > 0) {
      const shownThisSession = sessionStorage.getItem('recovery_dialog_shown');
      if (!shownThisSession) {
        setShowRecoveryDialog(true);
        sessionStorage.setItem('recovery_dialog_shown', 'true');
      }
    }
  }, [recoverableMeetings]);

  // Handle recovery with toast notifications and navigation
  const handleRecovery = async (meetingId: string) => {
    try {
      const result = await recoverMeeting(meetingId);

      if (result.success) {
        toast.success('Meeting recovered successfully!', {
          description: result.audioRecoveryStatus?.status === 'success'
            ? 'Transcripts and audio recovered'
            : 'Transcripts recovered (no audio available)',
          action: result.meetingId ? {
            label: 'View Meeting',
            onClick: () => {
              router.push(`/meeting-details?id=${result.meetingId}`);
            }
          } : undefined,
          duration: 10000,
        });

        // Refresh sidebar to show the newly recovered meeting
        await refetchMeetings();

        // If no more recoverable meetings, clear session flag so dialog can show again
        if (recoverableMeetings.length === 0) {
          sessionStorage.removeItem('recovery_dialog_shown');
        }

        // Auto-navigate after a short delay
        if (result.meetingId) {
          setTimeout(() => {
            router.push(`/meeting-details?id=${result.meetingId}`);
          }, 2000);
        }
      }
    } catch (error) {
      toast.error('Failed to recover meeting', {
        description: error instanceof Error ? error.message : 'Unknown error occurred',
      });
      throw error;
    }
  };

  // Handle dialog close - clear session flag if no meetings left
  const handleDialogClose = () => {
    setShowRecoveryDialog(false);
    // If user closes dialog and there are no more meetings, clear the flag
    // This allows the dialog to show again next session if new meetings appear
    if (recoverableMeetings.length === 0) {
      sessionStorage.removeItem('recovery_dialog_shown');
    }
  };

  useEffect(() => {
    if (recordingState.isRecording) {
      const interval = setInterval(() => {
        setBarHeights(prev => {
          const newHeights = [...prev];
          newHeights[0] = Math.random() * 20 + 10 + 'px';
          newHeights[1] = Math.random() * 20 + 10 + 'px';
          newHeights[2] = Math.random() * 20 + 10 + 'px';
          return newHeights;
        });
      }, 300);

      return () => clearInterval(interval);
    }
  }, [recordingState.isRecording]);

  // Computed values using global status
  const isProcessingStop = status === RecordingStatus.PROCESSING_TRANSCRIPTS || isProcessing;
  const isTranscriptionComplete = status === RecordingStatus.COMPLETED;
  // Blank homepage with recent meetings until a recording is actually underway;
  // ERROR is included so a failed start doesn't strand the user on an empty recording screen.
  const showIdleHomepage = status === RecordingStatus.IDLE || status === RecordingStatus.ERROR;

  // Synthesized meeting object for SummaryPanel/MeetingOptionsMenu - there's no
  // real SQLite row until the recording stops and saves.
  const meeting = {
    id: savedMeetingId || 'draft',
    title: meetingTitle,
    created_at: recordingStartRef.current,
  };

  const handleOpenMeetingFolder = async () => {
    if (!savedMeetingId) return;
    try {
      await invoke('open_meeting_folder', { meetingId: savedMeetingId });
    } catch (error) {
      console.error('Failed to open meeting folder:', error);
      toast.error('Failed to open recording folder');
    }
  };

  // Save model config to backend database and sync via event
  const handleSaveModelConfig = async (config?: ModelConfig) => {
    if (!config) return;
    try {
      await invoke('api_save_model_config', {
        provider: config.provider,
        model: config.model,
        whisperModel: config.whisperModel,
        apiKey: config.apiKey ?? null,
        ollamaEndpoint: config.ollamaEndpoint ?? null,
      });

      const { emit } = await import('@tauri-apps/api/event');
      await emit('model-config-updated', config);

      toast.success('Model settings saved successfully');
    } catch (error) {
      console.error('Failed to save model config:', error);
      toast.error('Failed to save model settings');
    }
  };

  return (
    <motion.div
      initial={{ opacity: 0, y: 20 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, ease: 'easeOut' }}
      className="flex flex-col h-screen bg-background"
    >
      {/* All Modals supported*/}
      <SettingsModals
        modals={modals}
        messages={messages}
        onClose={hideModal}
      />

      {/* Recovery Dialog */}
      <TranscriptRecovery
        isOpen={showRecoveryDialog}
        onClose={handleDialogClose}
        recoverableMeetings={recoverableMeetings}
        onRecover={handleRecovery}
        onDelete={deleteRecoverableMeeting}
        onLoadPreview={loadMeetingTranscripts}
      />
      <div className="flex flex-1 overflow-hidden">
        {showIdleHomepage ? (
          <HomeIdleView />
        ) : (
          <>
            <div className="relative flex-1 min-w-0 flex flex-col">
              <div className="absolute top-4 right-4 z-20 flex items-center gap-2">
                <MeetingOptionsMenu
                  transcriptCount={transcripts.length}
                  onCopyTranscript={copyTranscript}
                  onOpenMeetingFolder={handleOpenMeetingFolder}
                  meetingId={savedMeetingId ?? undefined}
                  meetingFolderPath={savedMeetingFolderPath}
                  showTranscript={showTranscript}
                  onToggleTranscript={() => setShowTranscript(v => !v)}
                  showTranscriptActions={isTranscriptionComplete}
                  showSummaryActions={false}
                  showSummaryGroup={isTranscriptionComplete}
                  modelConfig={modelConfig}
                  setModelConfig={setModelConfig}
                  onSaveModelConfig={handleSaveModelConfig}
                  onGenerateSummary={async () => { }}
                  customPrompt={''}
                  availableTemplates={templates.availableTemplates}
                  selectedTemplate={templates.selectedTemplate}
                  onTemplateSelect={templates.handleTemplateSelection}
                  isModelConfigLoading={false}
                  onCopySummary={async () => { }}
                  hasSummary={false}
                  languageValue={null}
                  languageLabel="Auto"
                  onLanguageChange={() => { }}
                />
              </div>
              <SummaryPanel
                meeting={meeting}
                meetingTitle={meetingTitle}
                onTitleChange={setMeetingTitle}
                isEditingTitle={draftNotes.isEditingTitle}
                onStartEditTitle={draftNotes.onStartEditTitle}
                onFinishEditTitle={draftNotes.onFinishEditTitle}
                summaryRef={draftNotes.blockNoteSummaryRef}
                aiSummary={null}
                summaryStatus="idle"
                onSaveSummary={draftNotes.onSaveSummary}
                onSummaryChange={draftNotes.onSummaryChange}
                onDirtyChange={draftNotes.onDirtyChange}
                summaryError={null}
                onRegenerateSummary={draftNotes.onRegenerateSummary}
                getSummaryStatusMessage={draftNotes.getSummaryStatusMessage}
              />
            </div>

            {showTranscript && (
              <TranscriptPanel
                isProcessingStop={isProcessingStop}
                isStopping={isStopping}
                showModal={showModal}
                onClose={() => setShowTranscript(false)}
              />
            )}
          </>
        )}

        {/* Recording controls - only show when permissions are granted or already recording and not showing status messages */}
        {(hasMicrophone || isRecording) &&
          status !== RecordingStatus.PROCESSING_TRANSCRIPTS &&
          status !== RecordingStatus.SAVING && (
            <div className="fixed bottom-12 left-0 right-0 z-10">
              <div
                className="flex justify-center pl-8 transition-[margin] duration-300"
                style={{
                  marginLeft: sidebarCollapsed ? '4rem' : '16rem'
                }}
              >
                <div className="w-2/3 max-w-[750px] flex items-center justify-center gap-3">
                  {!isRecording && <TranscriptionLanguageSelector />}
                  <RecordingControls
                    isRecording={recordingState.isRecording}
                    onRecordingStop={(callApi = true) => handleRecordingStop(callApi)}
                    onRecordingStart={handleRecordingStart}
                    onTranscriptReceived={() => { }} // Not actually used by RecordingControls
                    onStopInitiated={() => setIsStopping(true)}
                    barHeights={barHeights}
                    onTranscriptionError={(message) => {
                      showModal('errorAlert', message);
                    }}
                    isRecordingDisabled={isRecordingDisabled}
                    isParentProcessing={isProcessingStop}
                    selectedDevices={selectedDevices}
                    meetingName={meetingTitle}
                  />
                </div>
              </div>
            </div>
          )}

        {/* Status Overlays - Processing and Saving */}
        <StatusOverlays
          isProcessing={status === RecordingStatus.PROCESSING_TRANSCRIPTS && !recordingState.isRecording}
          isSaving={status === RecordingStatus.SAVING}
          sidebarCollapsed={sidebarCollapsed}
        />
      </div>
    </motion.div>
  );
}
