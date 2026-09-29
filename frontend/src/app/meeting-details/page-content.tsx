"use client";
import { useState, useEffect, useCallback, useRef, forwardRef, useImperativeHandle } from 'react';
import { motion } from 'framer-motion';
import { MeetingSummary, SummaryProcessResponse } from '@/types';
import Analytics from '@/lib/analytics';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { TranscriptPanel, TranscriptPanelRef } from '@/components/MeetingDetails/TranscriptPanel';
import { MeetingOptionsMenu } from '@/components/MeetingDetails/MeetingOptionsMenu';
import { SummaryPanel } from '@/components/MeetingDetails/SummaryPanel';
import { Tabs, TabsList, TabsTrigger, TabsContent } from '@/components/ui/tabs';
import { SummaryGeneratorButtonGroup } from '@/components/MeetingDetails/SummaryGeneratorButtonGroup';
import { ModelConfig } from '@/components/ModelSettingsModal';
import { Check, Loader2 } from 'lucide-react';

// Custom hooks
import { useSaveStatus } from '@/hooks/useSaveStatus';
import { useMeetingData } from '@/hooks/meeting-details/useMeetingData';
import { useSummaryGeneration } from '@/hooks/meeting-details/useSummaryGeneration';
import { useSummaryLanguage } from '@/hooks/meeting-details/useSummaryLanguage';
import { useTemplates } from '@/hooks/meeting-details/useTemplates';
import { useCopyOperations } from '@/hooks/meeting-details/useCopyOperations';
import { useMeetingOperations } from '@/hooks/meeting-details/useMeetingOperations';
import { useConfig } from '@/contexts/ConfigContext';
import { showGenerateControl } from '@/lib/summary-generation-ui';

export interface PageContentRef {
  // Flushes any pending debounced transcript edit before the caller unmounts
  // this tree (e.g. switching to a different meeting), so the edit isn't lost.
  saveEdits: () => Promise<void>;
}

const PageContent = forwardRef<PageContentRef, {
  meeting: any;
  summaryData: MeetingSummary | null;
  initialSummary: SummaryProcessResponse | null;
  shouldAutoGenerate?: boolean;
  onAutoGenerateComplete?: () => void;
  onMeetingUpdated?: () => Promise<void>;
  onRefetchTranscripts?: () => Promise<void>;
  // Pagination props
  segments?: any[];
  hasMore?: boolean;
  isLoadingMore?: boolean;
  totalCount?: number;
  loadedCount?: number;
  onLoadMore?: () => void;
}>(function PageContent({
  meeting,
  summaryData,
  initialSummary,
  shouldAutoGenerate = false,
  onAutoGenerateComplete,
  onMeetingUpdated,
  onRefetchTranscripts,
  // Used to size the transcript-options menu's Copy Transcript count
  segments,
  totalCount,
}, ref) {
  console.log('📄 PAGE CONTENT: Initializing with data:', {
    meetingId: meeting.id,
    summaryDataKeys: summaryData ? Object.keys(summaryData) : null,
    transcriptsCount: meeting.transcripts?.length
  });

  // State
  const [activeTab, setActiveTab] = useState<'summary' | 'transcript'>('summary');
  const [isTranscriptDirty, setIsTranscriptDirty] = useState(false);
  const [isTranscriptSaving, setIsTranscriptSaving] = useState(false);
  const [isSummaryDirty, setIsSummaryDirty] = useState(false);
  const [isSummarySaving, setIsSummarySaving] = useState(false);
  const transcriptPanelRef = useRef<TranscriptPanelRef>(null);

  useImperativeHandle(ref, () => ({
    saveEdits: async () => {
      await transcriptPanelRef.current?.saveEdits();
    },
  }), []);

  // Ref to store the modal open function from SummaryGeneratorButtonGroup
  const openModelSettingsRef = useRef<(() => void) | null>(null);
  const autoSwitchedSummaryMeetingIdsRef = useRef(new Set<string>());
  const manuallySelectedTabMeetingIdsRef = useRef(new Set<string>());
  const autoGenerationStartedMeetingIdRef = useRef<string | null>(null);

  // Get model config from ConfigContext
  const { modelConfig, setModelConfig, isModelConfigLoading } = useConfig();

  // Custom hooks
  const meetingData = useMeetingData({ meeting, summaryData, onMeetingUpdated });
  const templates = useTemplates();

  // Callback to register the modal open function
  const handleRegisterModalOpen = (openFn: () => void) => {
    console.log('📝 Registering modal open function in PageContent');
    openModelSettingsRef.current = openFn;
  };

  // Callback to trigger modal open (called from error handler)
  const handleOpenModelSettings = () => {
    console.log('🔔 Opening model settings from PageContent');
    if (openModelSettingsRef.current) {
      openModelSettingsRef.current();
    } else {
      console.warn('⚠️ Modal open function not yet registered');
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

      // Emit event so ConfigContext and other listeners stay in sync
      const { emit } = await import('@tauri-apps/api/event');
      await emit('model-config-updated', config);

      toast.success('Model settings saved successfully');
    } catch (error) {
      console.error('Failed to save model config:', error);
      toast.error('Failed to save model settings');
    }
  };

  const summaryGeneration = useSummaryGeneration({
    initialSummary,
    meeting,
    transcripts: meetingData.transcripts,
    modelConfig: modelConfig,
    isModelConfigLoading,
    selectedTemplate: templates.selectedTemplate,
    onMeetingUpdated,
    updateMeetingTitle: meetingData.updateMeetingTitle,
    setAiSummary: meetingData.setAiSummary,
    onOpenModelSettings: handleOpenModelSettings,
    getCurrentNotesMarkdown: async () => meetingData.blockNoteSummaryRef.current?.getMarkdown(),
    onPersistSummary: meetingData.handleSaveSummary,
  });

  // Resolve the user's live draft notes as AI context, then generate.
  const handleGenerateFromNotes = useCallback(async (_customPrompt: string, mode?: 'merge' | 'insert-below') => {
    const notesMarkdown = (await meetingData.blockNoteSummaryRef.current?.getMarkdown()) ?? '';
    await summaryGeneration.handleGenerateSummary(notesMarkdown, {
      mode,
      getCurrentNotesMarkdown: () => meetingData.blockNoteSummaryRef.current?.getMarkdown() ?? Promise.resolve(''),
    });
  }, [meetingData.blockNoteSummaryRef, summaryGeneration.handleGenerateSummary]);

  const copyOperations = useCopyOperations({
    meeting,
    transcripts: meetingData.transcripts,
    meetingTitle: meetingData.meetingTitle,
    aiSummary: meetingData.aiSummary,
    blockNoteSummaryRef: meetingData.blockNoteSummaryRef,
  });

  const meetingOperations = useMeetingOperations({
    meeting,
  });

  const summaryLanguage = useSummaryLanguage({ meetingId: meeting.id });

  const isSummaryLoading = summaryGeneration.summaryStatus === 'processing'
    || summaryGeneration.summaryStatus === 'summarizing'
    || summaryGeneration.summaryStatus === 'regenerating';

  const summarySaveStatus = useSaveStatus(
    meetingData.isTitleDirty || isSummaryDirty,
    meetingData.isTitleSaving || isSummarySaving
  );
  const transcriptSaveStatus = useSaveStatus(isTranscriptDirty, isTranscriptSaving);

  // Track page view
  useEffect(() => {
    Analytics.trackPageView('meeting_details');
  }, []);

  useEffect(() => {
    if (
      (meetingData.aiSummary || summaryGeneration.summaryStatus === 'completed')
      && !autoSwitchedSummaryMeetingIdsRef.current.has(meeting.id)
      && !manuallySelectedTabMeetingIdsRef.current.has(meeting.id)
    ) {
      autoSwitchedSummaryMeetingIdsRef.current.add(meeting.id);
      setActiveTab('summary');
    }
  }, [meeting.id, meetingData.aiSummary, summaryGeneration.summaryStatus]);

  // Auto-generate only after the model configuration has settled.
  useEffect(() => {
    if (
      !shouldAutoGenerate
      || summaryGeneration.summaryStatus !== 'idle'
      || isModelConfigLoading
      || meetingData.transcripts.length === 0
      || autoGenerationStartedMeetingIdRef.current === meeting.id
    ) {
      return;
    }

    autoGenerationStartedMeetingIdRef.current = meeting.id;
    console.log(`🤖 Auto-generating summary with ${modelConfig.provider}/${modelConfig.model}...`);
    onAutoGenerateComplete?.();
    void summaryGeneration.handleGenerateSummary('');
  }, [
    shouldAutoGenerate,
    meeting.id,
    meetingData.transcripts.length,
    isModelConfigLoading,
    modelConfig.provider,
    modelConfig.model,
    summaryGeneration.handleGenerateSummary,
    summaryGeneration.summaryStatus,
    onAutoGenerateComplete,
  ]);

  return (
    <motion.div
      initial={{ opacity: 0, y: 20 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, ease: 'easeOut' }}
      className="flex flex-col h-screen bg-background"
    >
      <div className="flex flex-1 overflow-hidden">
        <Tabs
          value={activeTab}
          onValueChange={(v) => {
            manuallySelectedTabMeetingIdsRef.current.add(meeting.id);
            setActiveTab(v as 'summary' | 'transcript');
          }}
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
              {showGenerateControl(!!meetingData.aiSummary, isSummaryLoading) && (
                <SummaryGeneratorButtonGroup
                  modelConfig={modelConfig}
                  setModelConfig={setModelConfig}
                  onSaveModelConfig={handleSaveModelConfig}
                  onGenerateSummary={handleGenerateFromNotes}
                  onStopGeneration={summaryGeneration.handleStopGeneration}
                  customPrompt={''}
                  summaryStatus={summaryGeneration.summaryStatus}
                  hasTranscripts={meetingData.transcripts.length > 0}
                  isModelConfigLoading={false}
                  onOpenModelSettings={handleRegisterModalOpen}
                />
              )}
              {!isSummaryLoading && (() => {
                const status = activeTab === 'transcript' ? transcriptSaveStatus : summarySaveStatus;
                if (status === 'idle') return null;

                return (
                  <div
                    className="flex items-center gap-1.5 px-2 text-[12px] font-medium text-muted-foreground"
                    aria-live="polite"
                  >
                    {status === 'saving' ? (
                      <>
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        <span>Saving…</span>
                      </>
                    ) : status === 'unsaved' ? (
                      <span>Unsaved changes</span>
                    ) : (
                      <>
                        <Check className="h-3.5 w-3.5" />
                        <span>Saved</span>
                      </>
                    )}
                  </div>
                );
              })()}
              <MeetingOptionsMenu
                transcriptCount={totalCount ?? segments?.length ?? 0}
                onCopyTranscript={copyOperations.handleCopyTranscript}
                onOpenMeetingFolder={meetingOperations.handleOpenMeetingFolder}
                meetingId={meeting.id}
                meetingFolderPath={meeting.folder_path}
                onRefetchTranscripts={onRefetchTranscripts}
                showSummaryActions={!!meetingData.aiSummary && !isSummaryLoading}
                modelConfig={modelConfig}
                setModelConfig={setModelConfig}
                onSaveModelConfig={handleSaveModelConfig}
                onGenerateSummary={(prompt, mode) => mode
                  ? handleGenerateFromNotes(prompt, mode)
                  : summaryGeneration.handleGenerateSummary(prompt)}
                customPrompt={''}
                availableTemplates={templates.availableTemplates}
                selectedTemplate={templates.selectedTemplate}
                onTemplateSelect={templates.handleTemplateSelection}
                isModelConfigLoading={false}
                onOpenModelSettings={handleRegisterModalOpen}
                onCopySummary={copyOperations.handleCopySummary}
                hasSummary={!!meetingData.aiSummary}
                languageValue={summaryLanguage.summaryLang}
                languageLabel={summaryLanguage.effectiveLangLabel}
                onLanguageChange={summaryLanguage.handleLangChange}
                languageAutoSubtitle={summaryLanguage.autoSubtitle}
              />
            </div>
          </div>
          <TabsContent
            value="summary"
            forceMount
            className="flex-1 min-h-0 mt-0 flex flex-col data-[state=inactive]:hidden"
          >
            <SummaryPanel
              meeting={meeting}
              meetingTitle={meetingData.meetingTitle}
              onTitleChange={meetingData.handleTitleChange}
              isEditingTitle={meetingData.isEditingTitle}
              onStartEditTitle={() => meetingData.setIsEditingTitle(true)}
              onFinishEditTitle={() => meetingData.setIsEditingTitle(false)}
              summaryRef={meetingData.blockNoteSummaryRef}
              aiSummary={meetingData.aiSummary}
              summaryStatus={summaryGeneration.summaryStatus}
              onSaveSummary={meetingData.handleSaveSummary}
              onSummaryChange={meetingData.handleSummaryChange}
              onDirtyChange={setIsSummaryDirty}
              onSavingChange={setIsSummarySaving}
              summaryError={summaryGeneration.summaryError}
              onRegenerateSummary={summaryGeneration.handleRegenerateSummary}
              getSummaryStatusMessage={summaryGeneration.getSummaryStatusMessage}
            />
          </TabsContent>
          <TabsContent
            value="transcript"
            forceMount
            className="flex-1 min-h-0 mt-0 flex flex-col data-[state=inactive]:hidden"
          >
            <TranscriptPanel
              ref={transcriptPanelRef}
              meetingId={meeting.id}
              onRefetchTranscripts={onRefetchTranscripts}
              onDirtyChange={setIsTranscriptDirty}
              onSavingChange={setIsTranscriptSaving}
            />
          </TabsContent>
        </Tabs>
      </div>
    </motion.div>
  );
});

export default PageContent;
