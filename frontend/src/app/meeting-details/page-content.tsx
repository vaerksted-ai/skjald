"use client";
import { useState, useEffect, useCallback, useRef } from 'react';
import { motion } from 'framer-motion';
import { Summary } from '@/types';
import Analytics from '@/lib/analytics';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { TranscriptPanel } from '@/components/MeetingDetails/TranscriptPanel';
import { MeetingOptionsMenu } from '@/components/MeetingDetails/MeetingOptionsMenu';
import { SummaryPanel } from '@/components/MeetingDetails/SummaryPanel';
import { SummaryGeneratorButtonGroup } from '@/components/MeetingDetails/SummaryGeneratorButtonGroup';
import { ModelConfig } from '@/components/ModelSettingsModal';
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import { Popover, PopoverTrigger, PopoverContent } from '@/components/ui/popover';
import { LanguagePickerPopover } from '@/components/LanguagePickerPopover';
import { Save, Loader2, Languages, ChevronDown } from 'lucide-react';

// Custom hooks
import { useMeetingData } from '@/hooks/meeting-details/useMeetingData';
import { useSummaryGeneration } from '@/hooks/meeting-details/useSummaryGeneration';
import { useSummaryLanguage } from '@/hooks/meeting-details/useSummaryLanguage';
import { useTemplates } from '@/hooks/meeting-details/useTemplates';
import { useCopyOperations } from '@/hooks/meeting-details/useCopyOperations';
import { useMeetingOperations } from '@/hooks/meeting-details/useMeetingOperations';
import { useConfig } from '@/contexts/ConfigContext';

export default function PageContent({
  meeting,
  summaryData,
  shouldAutoGenerate = false,
  onAutoGenerateComplete,
  onMeetingUpdated,
  onRefetchTranscripts,
  // Used to size the transcript-options menu's Copy Transcript count
  segments,
  totalCount,
}: {
  meeting: any;
  summaryData: Summary | null;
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
}) {
  console.log('📄 PAGE CONTENT: Initializing with data:', {
    meetingId: meeting.id,
    summaryDataKeys: summaryData ? Object.keys(summaryData) : null,
    transcriptsCount: meeting.transcripts?.length
  });

  // State
  const [showTranscript, setShowTranscript] = useState(false);
  const [langPickerOpen, setLangPickerOpen] = useState(false);

  // Ref to store the modal open function from SummaryGeneratorButtonGroup
  const openModelSettingsRef = useRef<(() => void) | null>(null);

  // Get model config from ConfigContext
  const { modelConfig, setModelConfig } = useConfig();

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
    meeting,
    transcripts: meetingData.transcripts,
    modelConfig: modelConfig,
    isModelConfigLoading: false, // ConfigContext loads on mount
    selectedTemplate: templates.selectedTemplate,
    onMeetingUpdated,
    updateMeetingTitle: meetingData.updateMeetingTitle,
    setAiSummary: meetingData.setAiSummary,
    onOpenModelSettings: handleOpenModelSettings,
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

  // Track page view
  useEffect(() => {
    Analytics.trackPageView('meeting_details');
  }, []);

  // Auto-generate summary when flag is set
  useEffect(() => {
    let cancelled = false;

    const autoGenerate = async () => {
      if (shouldAutoGenerate && meetingData.transcripts.length > 0 && !cancelled) {
        console.log(`🤖 Auto-generating summary with ${modelConfig.provider}/${modelConfig.model}...`);
        await summaryGeneration.handleGenerateSummary('');

        // Notify parent that auto-generation is complete (only if not cancelled)
        if (onAutoGenerateComplete && !cancelled) {
          onAutoGenerateComplete();
        }
      }
    };

    autoGenerate();

    // Cleanup: cancel if component unmounts or meeting changes
    return () => {
      cancelled = true;
    };
  }, [shouldAutoGenerate, meeting.id]); // Re-run if meeting changes

  const languageSlot = (
    <Popover open={langPickerOpen} onOpenChange={setLangPickerOpen}>
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          title={`Summary language: ${summaryLanguage.effectiveLangLabel}`}
          aria-label="Set summary language"
        >
          <Languages size={18} />
          <span className="hidden lg:inline">{summaryLanguage.effectiveLangLabel}</span>
          <ChevronDown size={14} className="text-gray-400" />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        className="w-auto p-0 border-0 shadow-none bg-transparent"
      >
        <LanguagePickerPopover
          value={summaryLanguage.summaryLang}
          onChange={(code) => {
            summaryLanguage.handleLangChange(code);
            setLangPickerOpen(false);
          }}
          onClose={() => setLangPickerOpen(false)}
          autoSubtitle={summaryLanguage.autoSubtitle}
        />
      </PopoverContent>
    </Popover>
  );

  return (
    <motion.div
      initial={{ opacity: 0, y: 20 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, ease: 'easeOut' }}
      className="flex flex-col h-screen bg-gray-50"
    >
      <div className="flex flex-1 overflow-hidden">
        <div className="relative flex-1 min-w-0 flex flex-col">
          <div className="absolute top-4 right-4 z-20 flex items-center gap-2">
            {!meetingData.aiSummary && (
              <SummaryGeneratorButtonGroup
                modelConfig={modelConfig}
                setModelConfig={setModelConfig}
                onSaveModelConfig={handleSaveModelConfig}
                onGenerateSummary={handleGenerateFromNotes}
                onStopGeneration={summaryGeneration.handleStopGeneration}
                customPrompt={''}
                summaryStatus={summaryGeneration.summaryStatus}
                availableTemplates={templates.availableTemplates}
                selectedTemplate={templates.selectedTemplate}
                onTemplateSelect={templates.handleTemplateSelection}
                hasTranscripts={meetingData.transcripts.length > 0}
                isModelConfigLoading={false}
                onOpenModelSettings={handleRegisterModalOpen}
                languageSlot={meetingData.transcripts.length > 0 ? languageSlot : undefined}
              />
            )}
            {!isSummaryLoading && (
              <TooltipProvider>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon"
                      className={(meetingData.isTitleDirty || (meetingData.blockNoteSummaryRef.current?.isDirty || false)) ? 'bg-green-200' : ''}
                      aria-label={meetingData.isSaving ? 'Saving' : 'Save Changes'}
                      onClick={() => {
                        Analytics.trackButtonClick('save_changes', 'meeting_details');
                        meetingData.saveAllChanges();
                      }}
                      disabled={meetingData.isSaving}
                    >
                      {meetingData.isSaving ? <Loader2 className="animate-spin" /> : <Save />}
                    </Button>
                  </TooltipTrigger>
                  <TooltipContent>
                    <p>{meetingData.isSaving ? 'Saving...' : 'Save Changes'}</p>
                  </TooltipContent>
                </Tooltip>
              </TooltipProvider>
            )}
            <MeetingOptionsMenu
              transcriptCount={totalCount ?? segments?.length ?? 0}
              onCopyTranscript={copyOperations.handleCopyTranscript}
              onOpenMeetingFolder={meetingOperations.handleOpenMeetingFolder}
              meetingId={meeting.id}
              meetingFolderPath={meeting.folder_path}
              onRefetchTranscripts={onRefetchTranscripts}
              showTranscript={showTranscript}
              onToggleTranscript={() => setShowTranscript(v => !v)}
              showSummaryActions={!!meetingData.aiSummary && !isSummaryLoading}
              modelConfig={modelConfig}
              setModelConfig={setModelConfig}
              onSaveModelConfig={handleSaveModelConfig}
              onGenerateSummary={summaryGeneration.handleGenerateSummary}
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
            onDirtyChange={meetingData.setIsSummaryDirty}
            summaryError={summaryGeneration.summaryError}
            onRegenerateSummary={summaryGeneration.handleRegenerateSummary}
            getSummaryStatusMessage={summaryGeneration.getSummaryStatusMessage}
          />
        </div>
        {showTranscript && (
          <TranscriptPanel
            meetingId={meeting.id}
            onRefetchTranscripts={onRefetchTranscripts}
            onClose={() => setShowTranscript(false)}
          />
        )}
      </div>
    </motion.div>
  );
}
