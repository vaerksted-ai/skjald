'use client';

import { useState, useEffect, useRef } from 'react';
import { motion } from 'framer-motion';
import { invoke } from '@tauri-apps/api/core';
import { RecordingControls } from '@/components/RecordingControls';
import { TranscriptionLanguageSelector, languageName } from '@/components/TranscriptionLanguageSelector';
import { LatestTranscriptLine } from '@/components/LatestTranscriptLine';
import { formatDuration } from '@/lib/utils';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { usePermissionCheck } from '@/hooks/usePermissionCheck';
import { useRecordingState, RecordingStatus } from '@/contexts/RecordingStateContext';
import { useTranscripts } from '@/contexts/TranscriptContext';
import { useConfig } from '@/contexts/ConfigContext';
import { StatusOverlays } from '@/app/_components/StatusOverlays';
import Analytics from '@/lib/analytics';
import { SettingsModals } from './_components/SettingsModal';
import { TranscriptPanel } from './_components/TranscriptPanel';
import { EmptyHomeView } from './_components/EmptyHomeView';
import { IosHomeTimeline } from '@/components/ios/home/IosHomeTimeline';
import { IosRecordingScreen } from '@/components/ios/recording/IosRecordingScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs';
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
  const [activeTab, setActiveTab] = useState<'summary' | 'transcript'>('summary');
  const recordingStartRef = useRef<string>(new Date().toISOString());

  // Use contexts for state management
  const { meetingTitle, setMeetingTitle, transcripts, copyTranscript } = useTranscripts();
  const { transcriptModelConfig, modelConfig, setModelConfig, selectedLanguage } = useConfig();
  const recordingState = useRecordingState();

  // Extract status from global state
  const { status, isStopping, isProcessing, isSaving } = recordingState;

  // Hooks
  const { hasMicrophone } = usePermissionCheck();
  const { meetings, setCurrentMeeting, setIsMeetingActive, isCollapsed: sidebarCollapsed, refetchMeetings } = useSidebar();
  // The iPhone shell has no sidebar to clear, and its own record bar owns the bottom edge.
  const isIOSPhone = useIsIOSPhone();
  const contentOffset = isIOSPhone ? '0' : sidebarCollapsed ? '4rem' : '16rem';
  const router = useRouter();

  // useIsIOSPhone() starts false on every mount and only corrects itself once its
  // own effect has run (see its comment). If this redirect effect used isIOSPhone
  // directly, it would fire once with the stale false on that very first commit -
  // including on iPhone, and including when this route is reached by tapping the
  // iOS back button - replacing the '/' history entry with meeting-details before
  // the corrected re-render ever happens. That both strands the user on the wrong
  // page and eats the '/' entry, so back from meeting-details just lands on '/'
  // again and re-triggers the same race. Wait one extra effect cycle so isIOSPhone
  // is known-correct before this can navigate anywhere.
  const [platformReady, setPlatformReady] = useState(false);
  useEffect(() => {
    setPlatformReady(true);
  }, []);

  // Captured once during the initial render, before any effect (including
  // useRecordingStart's below) can clear it - the redirect effect now runs an
  // extra time (see platformReady above), and re-reading sessionStorage live at
  // that point could see the flag already cleared by then.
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
      platformReady &&
      showIdle &&
      !isIOSPhone &&
      latestMeeting &&
      !hadAutoStartFlag
    ) {
      setCurrentMeeting({ id: latestMeeting.id, title: latestMeeting.title });
      router.replace(`/meeting-details?id=${latestMeeting.id}`);
    }
  }, [platformReady, status, isIOSPhone, meetings, hadAutoStartFlag, setCurrentMeeting, router]);

  const { modals, messages, showModal, hideModal } = useModalState(transcriptModelConfig);
  const { setIsRecordingDisabled } = useRecordingStateSync(isRecording, setIsRecordingState, setIsMeetingActive);
  // Return value unused: the sidebar footer is the sole start-recording entry point now,
  // but this hook's auto-start-on-navigation and start-from-sidebar-event listeners must stay mounted.
  useRecordingStart(isRecording, setIsRecordingState, showModal);

  // Draft notes editor (local-only state until the meeting is saved to SQLite)
  const draftNotes = useDraftNotes();
  const templates = useTemplates();

  // Get handleRecordingStop function (state comes from global context)
  const { handleRecordingStop, savedMeetingId, savedMeetingFolderPath } = useRecordingStop(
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
  const latestMeeting = meetings[0];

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
          isIOSPhone ? (
            <IosHomeTimeline />
          ) : latestMeeting ? null : (
            <EmptyHomeView />
          )
        ) : isIOSPhone ? (
          <IosRecordingScreen />
        ) : (
          <Tabs
            value={activeTab}
            onValueChange={(v) => setActiveTab(v as 'summary' | 'transcript')}
            className="flex-1 min-w-0 flex flex-col"
          >
            <div className="sticky top-0 z-20 flex h-[62px] shrink-0 items-center gap-3 border-b border-border/60 bg-background/80 px-6 backdrop-blur-xl">
              <TabsList className="rounded-full border border-border/60 bg-muted/70 p-[3px] shadow-inner">
                <TabsTrigger
                  value="summary"
                  className="rounded-full px-4 py-1.5 text-[13px] font-semibold text-muted-foreground data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-sm"
                >
                  Summary
                </TabsTrigger>
                <TabsTrigger
                  value="transcript"
                  className="rounded-full px-4 py-1.5 text-[13px] font-semibold text-muted-foreground data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-sm"
                >
                  Transcript
                </TabsTrigger>
              </TabsList>
              <div className="ml-auto flex items-center gap-2">
                <MeetingOptionsMenu
                  transcriptCount={transcripts.length}
                  onCopyTranscript={copyTranscript}
                  onOpenMeetingFolder={handleOpenMeetingFolder}
                  meetingId={savedMeetingId ?? undefined}
                  meetingFolderPath={savedMeetingFolderPath}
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
            </div>

            {recordingState.isRecording && (
              <div className="flex flex-col items-center gap-3 pb-4 pt-6 shrink-0">
                <div className="flex items-center gap-2">
                  <div
                    className={`h-2 w-2 rounded-full ${recordingState.isPaused ? 'bg-warning' : 'animate-pulse bg-destructive'
                      }`}
                  />
                  <span className="mono-label text-muted-foreground">
                    {recordingState.isPaused ? 'Paused' : 'Recording'}
                  </span>
                </div>
                <div className="font-mono text-5xl font-medium tabular-nums text-foreground">
                  {formatDuration(Math.floor(recordingState.activeDuration ?? 0))}
                </div>
                <div className="flex items-center gap-3">
                  <span className="mono-label rounded-full border border-border bg-muted/50 px-2.5 py-1 text-muted-foreground">
                    {languageName(selectedLanguage)}
                  </span>
                  <div className="flex h-5 items-end gap-1">
                    {barHeights.map((height, index) => (
                      <div
                        key={index}
                        className={`w-1 rounded-full transition-all duration-200 ${recordingState.isPaused ? 'bg-warning' : 'bg-destructive'
                          }`}
                        style={{
                          height: recordingState.isPaused ? '4px' : height,
                          opacity: recordingState.isPaused ? 0.6 : 1,
                        }}
                      />
                    ))}
                  </div>
                </div>
                <LatestTranscriptLine />
              </div>
            )}

            <TabsContent
              value="summary"
              forceMount
              className="flex-1 min-h-0 mt-0 flex flex-col data-[state=inactive]:hidden"
            >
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
            </TabsContent>
            <TabsContent
              value="transcript"
              className="flex-1 min-h-0 mt-0 flex flex-col data-[state=inactive]:hidden"
            >
              <TranscriptPanel
                isProcessingStop={isProcessingStop}
                isStopping={isStopping}
                showModal={showModal}
              />
            </TabsContent>
          </Tabs>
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

        {/* Language picker - reachable pre-recording; the Sidebar footer is the sole start/stop control.
            The iPhone shell has no picker here: detection is automatic there and the design has
            no language button on the sessions screen. */}
        {!isIOSPhone &&
          !isRecording &&
          status !== RecordingStatus.PROCESSING_TRANSCRIPTS &&
          status !== RecordingStatus.SAVING && (
            <div
              className="fixed left-0 right-0 z-10"
              style={{ bottom: '3rem' }}
            >
              <div
                className="flex justify-center transition-[margin] duration-300"
                style={{
                  marginLeft: contentOffset
                }}
              >
                <TranscriptionLanguageSelector />
              </div>
            </div>
          )}

        {/* Status Overlays - Processing and Saving */}
        <StatusOverlays
          isProcessing={status === RecordingStatus.PROCESSING_TRANSCRIPTS && !recordingState.isRecording}
          isSaving={status === RecordingStatus.SAVING}
          contentOffset={contentOffset}
        />
      </div>
    </motion.div>
  );
}
