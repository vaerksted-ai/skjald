"use client";

import { useCallback, useState } from 'react';
import { ModelConfig, ModelSettingsModal } from '@/components/ModelSettingsModal';
import {
  Dialog,
  DialogContent,
  DialogTitle,
} from '@/components/ui/dialog';
import { VisuallyHidden } from '@/components/ui/visually-hidden';
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
  DropdownMenuSub,
  DropdownMenuSubTrigger,
  DropdownMenuSubContent,
} from '@/components/ui/dropdown-menu';
import {
  MoreVertical,
  Copy,
  FolderOpen,
  RefreshCw,
  FileText,
  EyeOff,
  Sparkles,
  Loader2,
  Check,
  Languages,
  ChevronRight,
  ChevronLeft,
} from 'lucide-react';
import Analytics from '@/lib/analytics';
import { RetranscribeDialog } from './RetranscribeDialog';
import { useConfig } from '@/contexts/ConfigContext';
import { useSummaryGenerationTrigger } from '@/hooks/meeting-details/useSummaryGenerationTrigger';
import { useRerunDiarization } from '@/hooks/meeting-details/useRerunDiarization';
import { useRetranscription } from '@/hooks/meeting-details/useRetranscription';
import { useTranscriptLanguagePreferences } from '@/hooks/useTranscriptLanguagePreferences';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { WHISPER_LANGUAGES } from '@/components/LanguageSelection';
import { LANGUAGE_OPTIONS } from '@/lib/summary-languages';

function transcriptLanguageName(code: string): string {
  return WHISPER_LANGUAGES.find((lang) => lang.code === code)?.name || code;
}

interface MeetingOptionsMenuProps {
  // Transcript
  transcriptCount: number;
  onCopyTranscript: () => void;
  onOpenMeetingFolder: () => Promise<void>;
  meetingId?: string;
  meetingFolderPath?: string | null;
  onRefetchTranscripts?: () => Promise<void>;
  // Omit both when a tabbed layout already provides transcript/summary switching
  showTranscript?: boolean;
  onToggleTranscript?: () => void;
  // Hides "Open Recording Folder" / "Retranscribe" / "Copy Transcript" (e.g. while a recording is still transcribing)
  showTranscriptActions?: boolean;

  // Summary (only shown when a summary exists and isn't currently generating)
  showSummaryActions: boolean;
  // Hides the entire Summary section (e.g. while a recording is still transcribing)
  showSummaryGroup?: boolean;
  modelConfig: ModelConfig;
  setModelConfig: (config: ModelConfig | ((prev: ModelConfig) => ModelConfig)) => void;
  onSaveModelConfig: (config?: ModelConfig) => Promise<void>;
  onGenerateSummary: (customPrompt: string, mode?: 'merge' | 'insert-below') => Promise<void>;
  customPrompt: string;
  availableTemplates: Array<{ id: string, name: string, description: string }>;
  selectedTemplate: string;
  onTemplateSelect: (templateId: string, templateName: string) => void;
  isModelConfigLoading?: boolean;
  onOpenModelSettings?: (openFn: () => void) => void;
  onCopySummary: () => Promise<void>;
  hasSummary: boolean;
  languageValue: string | null;
  languageLabel: string;
  onLanguageChange: (code: string | null) => void;
  languageAutoSubtitle?: string;
}

export function MeetingOptionsMenu({
  transcriptCount,
  onCopyTranscript,
  onOpenMeetingFolder,
  meetingId,
  meetingFolderPath,
  onRefetchTranscripts,
  showTranscript,
  onToggleTranscript,
  showTranscriptActions = true,
  showSummaryActions,
  showSummaryGroup = true,
  modelConfig,
  setModelConfig,
  onSaveModelConfig,
  onGenerateSummary,
  customPrompt,
  availableTemplates,
  selectedTemplate,
  onTemplateSelect,
  isModelConfigLoading = false,
  onOpenModelSettings,
  onCopySummary,
  hasSummary,
  languageValue,
  languageLabel,
  onLanguageChange,
  languageAutoSubtitle,
}: MeetingOptionsMenuProps) {
  const { transcriptModelConfig } = useConfig();
  const isIOSPhone = useIsIOSPhone();
  const [showRetranscribeDialog, setShowRetranscribeDialog] = useState(false);
  // On iPhone the "..." menu is too narrow for Radix's side-flyout submenus to fit
  // beside it (see dropdown-menu.tsx), so instead of Summary Language / Summary
  // Template / Retranscribe opening a flyout, they drill into the same menu panel.
  const [mobileSubmenu, setMobileSubmenu] = useState<null | 'language' | 'template' | 'retranscribe'>(null);
  const { default_language: retranscribeDefaultLanguage, quick_select_languages: retranscribeQuickLanguages } =
    useTranscriptLanguagePreferences();
  const { isCheckingModels, settingsDialogOpen, setSettingsDialogOpen, generate } =
    useSummaryGenerationTrigger({ modelConfig, onGenerateSummary, customPrompt, onOpenModelSettings });
  const { isProcessing: isRerunningDiarization, rerun: rerunDiarization } = useRerunDiarization({
    meetingId,
    onComplete: onRefetchTranscripts,
  });

  const handleRetranscribeComplete = useCallback(async () => {
    if (onRefetchTranscripts) {
      await onRefetchTranscripts();
    }
    // Retranscription only regenerates transcript text and drops any prior
    // speaker labels as a side effect (it never sets speaker_id). Chain a
    // diarization rerun immediately after so one menu action reliably
    // produces both fresh text and speaker labels, since users don't
    // distinguish the two steps.
    rerunDiarization();
  }, [onRefetchTranscripts, rerunDiarization]);

  const retranscription = useRetranscription({
    meetingId,
    meetingFolderPath,
    onComplete: handleRetranscribeComplete,
  });
  const isRetranscribeBusy = retranscription.isProcessing || isRerunningDiarization;

  const summaryLanguageItems = (
    <>
      <DropdownMenuItem
        onClick={() => onLanguageChange(null)}
        title={languageAutoSubtitle}
        className="flex items-center justify-between gap-2"
      >
        <span>Auto</span>
        {languageValue === null && (
          <Check className="h-4 w-4 text-green-600" />
        )}
      </DropdownMenuItem>
      {LANGUAGE_OPTIONS.map((option) => (
        <DropdownMenuItem
          key={option.code}
          onClick={() => onLanguageChange(option.code)}
          className="flex items-center justify-between gap-2"
        >
          <span>{option.label}</span>
          {languageValue === option.code && (
            <Check className="h-4 w-4 text-green-600" />
          )}
        </DropdownMenuItem>
      ))}
    </>
  );

  const summaryTemplateItems = (
    <>
      {availableTemplates.map((template) => (
        <DropdownMenuItem
          key={template.id}
          onClick={() => onTemplateSelect(template.id, template.name)}
          title={template.description}
          className="flex items-center justify-between gap-2"
        >
          <span>{template.name}</span>
          {selectedTemplate === template.id && (
            <Check className="h-4 w-4 text-green-600" />
          )}
        </DropdownMenuItem>
      ))}
    </>
  );

  const retranscribeItems = (
    <>
      {[
        'auto',
        ...[retranscribeDefaultLanguage, ...retranscribeQuickLanguages].filter(
          (code, index, all) =>
            code && code !== 'auto' && code !== 'auto-translate' && all.indexOf(code) === index
        ),
      ].map((code) => (
        <DropdownMenuItem
          key={code}
          onClick={() => {
            Analytics.trackButtonClick('enhance_transcript', 'meeting_details');
            // Parakeet has no language selection and always auto-detects.
            const isParakeet = transcriptModelConfig.provider === 'parakeet';
            const language = code === 'auto' || isParakeet ? null : code;
            retranscription.start({ language, model: null, provider: isParakeet ? 'parakeet' : null });
          }}
        >
          {code === 'auto' ? 'Auto-detect' : transcriptLanguageName(code)}
        </DropdownMenuItem>
      ))}
      <DropdownMenuSeparator />
      <DropdownMenuItem
        onClick={() => {
          Analytics.trackButtonClick('enhance_transcript', 'meeting_details');
          setShowRetranscribeDialog(true);
        }}
      >
        Choose model &amp; more languages…
      </DropdownMenuItem>
    </>
  );

  return (
    <TooltipProvider>
      {retranscription.isProcessing && (
        <div className="flex items-center gap-2 rounded-full border border-border bg-card px-3 py-1.5 text-sm text-muted-foreground">
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
          <span>
            {retranscription.progress
              ? `${retranscription.progress.message} (${retranscription.progress.progress_percentage}%)`
              : 'Retranscribing…'}
          </span>
          <button
            type="button"
            onClick={() => retranscription.cancel()}
            className="text-xs underline underline-offset-2 hover:text-foreground"
          >
            Cancel
          </button>
        </div>
      )}
      <DropdownMenu onOpenChange={(open) => { if (!open) setMobileSubmenu(null); }}>
        <Tooltip>
          <TooltipTrigger asChild>
            <DropdownMenuTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                className="h-9 w-9 rounded-xl border border-border/60 bg-card/60 shadow-inner hover:bg-muted"
                aria-label="Meeting options"
              >
                <MoreVertical size={18} />
              </Button>
            </DropdownMenuTrigger>
          </TooltipTrigger>
          <TooltipContent>
            <p>Meeting options</p>
          </TooltipContent>
        </Tooltip>
        <DropdownMenuContent align="end">
          {isIOSPhone && mobileSubmenu ? (
            <>
              <DropdownMenuItem
                onSelect={(event) => {
                  event.preventDefault();
                  setMobileSubmenu(null);
                }}
              >
                <ChevronLeft className="h-4 w-4" />
                Back
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              {mobileSubmenu === 'language' && summaryLanguageItems}
              {mobileSubmenu === 'template' && summaryTemplateItems}
              {mobileSubmenu === 'retranscribe' && retranscribeItems}
            </>
          ) : (
            <>
              {showSummaryGroup && (
                <>
                  <DropdownMenuLabel>Summary</DropdownMenuLabel>

                  {showSummaryActions && (
                    <>
                      <DropdownMenuItem
                        onClick={() => {
                          Analytics.trackButtonClick('generate_summary', 'meeting_details');
                          generate();
                        }}
                        disabled={isCheckingModels || isModelConfigLoading}
                      >
                        {isCheckingModels || isModelConfigLoading ? (
                          <Loader2 className="h-4 w-4 animate-spin" />
                        ) : (
                          <Sparkles className="h-4 w-4" />
                        )}
                        Regenerate AI Summary
                      </DropdownMenuItem>

                      <DropdownMenuItem
                        onClick={() => {
                          Analytics.trackButtonClick('regenerate_summary_merge', 'meeting_details');
                          generate('merge');
                        }}
                        disabled={isCheckingModels || isModelConfigLoading}
                        title="AI takes your current text into account and replaces it with a unified summary"
                      >
                        <Sparkles className="h-4 w-4" />
                        Regenerate using my text
                      </DropdownMenuItem>

                      <DropdownMenuItem
                        onClick={() => {
                          Analytics.trackButtonClick('regenerate_summary_insert_below', 'meeting_details');
                          generate('insert-below');
                        }}
                        disabled={isCheckingModels || isModelConfigLoading}
                        title="Keeps your current text and adds a new AI summary below it"
                      >
                        <Sparkles className="h-4 w-4" />
                        Add summary below my text
                      </DropdownMenuItem>

                      <DropdownMenuItem
                        onClick={() => {
                          Analytics.trackButtonClick('copy_summary', 'meeting_details');
                          onCopySummary();
                        }}
                        disabled={!hasSummary}
                      >
                        <Copy className="h-4 w-4" />
                        Copy Summary
                      </DropdownMenuItem>
                    </>
                  )}

                  {isIOSPhone ? (
                    <DropdownMenuItem
                      onSelect={(event) => {
                        event.preventDefault();
                        setMobileSubmenu('language');
                      }}
                    >
                      <Languages className="h-4 w-4" />
                      Summary Language
                      <ChevronRight className="ml-auto h-4 w-4 text-muted-foreground" />
                    </DropdownMenuItem>
                  ) : (
                    <DropdownMenuSub>
                      <DropdownMenuSubTrigger>
                        <Languages className="h-4 w-4" />
                        Summary Language
                      </DropdownMenuSubTrigger>
                      <DropdownMenuSubContent className="max-h-80 overflow-y-auto">
                        {summaryLanguageItems}
                      </DropdownMenuSubContent>
                    </DropdownMenuSub>
                  )}

                  {availableTemplates.length > 0 && (
                    isIOSPhone ? (
                      <DropdownMenuItem
                        onSelect={(event) => {
                          event.preventDefault();
                          setMobileSubmenu('template');
                        }}
                      >
                        <FileText className="h-4 w-4" />
                        Summary Template
                        <ChevronRight className="ml-auto h-4 w-4 text-muted-foreground" />
                      </DropdownMenuItem>
                    ) : (
                      <DropdownMenuSub>
                        <DropdownMenuSubTrigger>
                          <FileText className="h-4 w-4" />
                          Summary Template
                        </DropdownMenuSubTrigger>
                        <DropdownMenuSubContent>
                          {summaryTemplateItems}
                        </DropdownMenuSubContent>
                      </DropdownMenuSub>
                    )
                  )}

                  <DropdownMenuSeparator />
                </>
              )}

              <DropdownMenuLabel>Transcript</DropdownMenuLabel>
              {showTranscriptActions && (
                <>
                  {!isIOSPhone && (
                    <DropdownMenuItem
                      onClick={() => {
                        Analytics.trackButtonClick('open_recording_folder', 'meeting_details');
                        onOpenMeetingFolder();
                      }}
                    >
                      <FolderOpen className="h-4 w-4" />
                      Open Recording Folder
                    </DropdownMenuItem>
                  )}

                  {meetingId && meetingFolderPath && (
                    isIOSPhone ? (
                      <DropdownMenuItem
                        disabled={isRetranscribeBusy}
                        onSelect={(event) => {
                          event.preventDefault();
                          setMobileSubmenu('retranscribe');
                        }}
                      >
                        {isRetranscribeBusy ? (
                          <Loader2 className="h-4 w-4 animate-spin" />
                        ) : (
                          <RefreshCw className="h-4 w-4" />
                        )}
                        {retranscription.isProcessing
                          ? 'Retranscribing…'
                          : isRerunningDiarization
                            ? 'Identifying speakers…'
                            : 'Retranscribe'}
                        <ChevronRight className="ml-auto h-4 w-4 text-muted-foreground" />
                      </DropdownMenuItem>
                    ) : (
                      <DropdownMenuSub>
                        <DropdownMenuSubTrigger disabled={isRetranscribeBusy}>
                          {isRetranscribeBusy ? (
                            <Loader2 className="h-4 w-4 animate-spin" />
                          ) : (
                            <RefreshCw className="h-4 w-4" />
                          )}
                          {retranscription.isProcessing
                            ? 'Retranscribing…'
                            : isRerunningDiarization
                              ? 'Identifying speakers…'
                              : 'Retranscribe'}
                        </DropdownMenuSubTrigger>
                        <DropdownMenuSubContent className="max-h-80 overflow-y-auto">
                          {retranscribeItems}
                        </DropdownMenuSubContent>
                      </DropdownMenuSub>
                    )
                  )}

                  <DropdownMenuItem
                    onClick={() => {
                      Analytics.trackButtonClick('copy_transcript', 'meeting_details');
                      onCopyTranscript();
                    }}
                    disabled={transcriptCount === 0}
                  >
                    <Copy className="h-4 w-4" />
                    Copy Transcript
                  </DropdownMenuItem>
                </>
              )}

              {onToggleTranscript && (
                <DropdownMenuItem
                  onClick={() => {
                    Analytics.trackButtonClick(showTranscript ? 'hide_transcript' : 'view_transcript', 'meeting_details');
                    onToggleTranscript();
                  }}
                >
                  {showTranscript ? <EyeOff className="h-4 w-4" /> : <FileText className="h-4 w-4" />}
                  {showTranscript ? 'Hide Transcript' : 'View Transcript'}
                </DropdownMenuItem>
              )}
            </>
          )}
        </DropdownMenuContent>
      </DropdownMenu>

      {meetingId && meetingFolderPath && (
        <RetranscribeDialog
          open={showRetranscribeDialog}
          onOpenChange={setShowRetranscribeDialog}
          meetingFolderPath={meetingFolderPath}
          isProcessing={retranscription.isProcessing}
          onStart={retranscription.start}
        />
      )}

      <Dialog open={settingsDialogOpen} onOpenChange={setSettingsDialogOpen}>
        <DialogContent aria-describedby={undefined}>
          <VisuallyHidden>
            <DialogTitle>Model Settings</DialogTitle>
          </VisuallyHidden>
          <ModelSettingsModal
            onSave={async (config) => {
              await onSaveModelConfig(config);
              setSettingsDialogOpen(false);
            }}
            modelConfig={modelConfig}
            setModelConfig={setModelConfig}
            skipInitialFetch={true}
            layout="dialog"
          />
        </DialogContent>
      </Dialog>
    </TooltipProvider>
  );
}
