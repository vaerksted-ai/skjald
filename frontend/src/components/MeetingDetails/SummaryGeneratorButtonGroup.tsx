"use client";

import { ModelConfig, ModelSettingsModal } from '@/components/ModelSettingsModal';
import {
  Dialog,
  DialogContent,
  DialogTitle,
} from "@/components/ui/dialog"
import { VisuallyHidden } from "@/components/ui/visually-hidden"
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Sparkles, Loader2, Square, ChevronDown } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { useSummaryGenerationTrigger } from '@/hooks/meeting-details/useSummaryGenerationTrigger';
import { useIsIOSPhone } from '@/hooks/usePlatform';

interface SummaryGeneratorButtonGroupProps {
  modelConfig: ModelConfig;
  setModelConfig: (config: ModelConfig | ((prev: ModelConfig) => ModelConfig)) => void;
  onSaveModelConfig: (config?: ModelConfig) => Promise<void>;
  onGenerateSummary: (customPrompt: string, mode?: 'merge' | 'insert-below') => Promise<void>;
  onStopGeneration: () => void;
  customPrompt: string;
  summaryStatus: 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';
  hasTranscripts?: boolean;
  isModelConfigLoading?: boolean;
  onOpenModelSettings?: (openFn: () => void) => void;
}

export function SummaryGeneratorButtonGroup({
  modelConfig,
  setModelConfig,
  onSaveModelConfig,
  onGenerateSummary,
  onStopGeneration,
  customPrompt,
  summaryStatus,
  hasTranscripts = true,
  isModelConfigLoading = false,
  onOpenModelSettings,
}: SummaryGeneratorButtonGroupProps) {
  const { isCheckingModels, settingsDialogOpen, setSettingsDialogOpen, generate } =
    useSummaryGenerationTrigger({ modelConfig, onGenerateSummary, customPrompt, onOpenModelSettings });
  const isIOSPhone = useIsIOSPhone();

  if (!hasTranscripts) {
    return null;
  }

  const isGenerating = summaryStatus === 'processing' || summaryStatus === 'summarizing' || summaryStatus === 'regenerating';

  return (
    <TooltipProvider>
      {/* Generate Summary dropdown or Stop button */}
      {isGenerating ? (
        <Tooltip>
          <TooltipTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              className="h-9 w-9 rounded-xl border border-border/60 bg-card/60 text-destructive shadow-inner hover:bg-destructive/10"
              onClick={() => {
                Analytics.trackButtonClick('stop_summary_generation', 'meeting_details');
                onStopGeneration();
              }}
              aria-label="Stop summary generation"
            >
              <Square size={16} fill="currentColor" />
            </Button>
          </TooltipTrigger>
          <TooltipContent>
            <p>Stop summary generation</p>
          </TooltipContent>
        </Tooltip>
      ) : (
        <DropdownMenu>
          <Tooltip>
            <TooltipTrigger asChild>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="ghost"
                  className={
                    isIOSPhone
                      ? "h-9 w-9 rounded-full bg-foreground p-0 text-background shadow-sm hover:bg-foreground/90 hover:text-background"
                      : "h-9 gap-1.5 rounded-full bg-foreground px-4 text-[13px] font-semibold text-background shadow-sm hover:bg-foreground/90 hover:text-background"
                  }
                  disabled={isCheckingModels || isModelConfigLoading}
                  aria-label="Generate AI Summary"
                >
                  {isCheckingModels || isModelConfigLoading ? (
                    <Loader2 className="animate-spin" size={16} />
                  ) : (
                    <Sparkles size={16} />
                  )}
                  {!isIOSPhone && (
                    <>
                      <span>Generate Summary</span>
                      <ChevronDown size={14} className="text-background/60" />
                    </>
                  )}
                </Button>
              </DropdownMenuTrigger>
            </TooltipTrigger>
            <TooltipContent>
              <p>
                {isModelConfigLoading
                  ? 'Loading model configuration...'
                  : isCheckingModels
                    ? 'Checking models...'
                    : 'Generate AI Summary'}
              </p>
            </TooltipContent>
          </Tooltip>
          <DropdownMenuContent align="end">
            <DropdownMenuItem
              onClick={() => {
                Analytics.trackButtonClick('generate_summary_merge', 'meeting_details');
                generate('merge');
              }}
              title="AI incorporates your notes and replaces them with a unified summary"
            >
              Merge Summary
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={() => {
                Analytics.trackButtonClick('generate_summary_insert_below', 'meeting_details');
                generate('insert-below');
              }}
              title="Keeps your notes and adds the AI summary below them"
            >
              Insert Summary Below
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      )}

      {/* Settings dialog: only opened programmatically when generation fails due to missing/invalid model config */}
      <Dialog open={settingsDialogOpen} onOpenChange={setSettingsDialogOpen}>
        <DialogContent
          aria-describedby={undefined}
        >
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
