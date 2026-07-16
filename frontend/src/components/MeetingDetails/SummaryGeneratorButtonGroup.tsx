"use client";

import { ModelConfig, ModelSettingsModal } from '@/components/ModelSettingsModal';
import {
  Dialog,
  DialogContent,
  DialogTrigger,
  DialogTitle,
} from "@/components/ui/dialog"
import { VisuallyHidden } from "@/components/ui/visually-hidden"
import { Button } from '@/components/ui/button';
import { ButtonGroup } from '@/components/ui/button-group';
import { Tooltip, TooltipContent, TooltipTrigger, TooltipProvider } from '@/components/ui/tooltip';
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import { Sparkles, Settings, Loader2, FileText, Check, Square, ChevronDown, GitMerge, ArrowDownToLine } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { ReactNode } from 'react';
import { useSummaryGenerationTrigger } from '@/hooks/meeting-details/useSummaryGenerationTrigger';

interface SummaryGeneratorButtonGroupProps {
  languageSlot?: ReactNode;
  modelConfig: ModelConfig;
  setModelConfig: (config: ModelConfig | ((prev: ModelConfig) => ModelConfig)) => void;
  onSaveModelConfig: (config?: ModelConfig) => Promise<void>;
  onGenerateSummary: (customPrompt: string, mode?: 'merge' | 'insert-below') => Promise<void>;
  onStopGeneration: () => void;
  customPrompt: string;
  summaryStatus: 'idle' | 'processing' | 'summarizing' | 'regenerating' | 'completed' | 'error';
  availableTemplates: Array<{ id: string, name: string, description: string }>;
  selectedTemplate: string;
  onTemplateSelect: (templateId: string, templateName: string) => void;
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
  availableTemplates,
  selectedTemplate,
  onTemplateSelect,
  hasTranscripts = true,
  isModelConfigLoading = false,
  onOpenModelSettings,
  languageSlot
}: SummaryGeneratorButtonGroupProps) {
  const { isCheckingModels, settingsDialogOpen, setSettingsDialogOpen, generate } =
    useSummaryGenerationTrigger({ modelConfig, onGenerateSummary, customPrompt, onOpenModelSettings });

  if (!hasTranscripts) {
    return null;
  }

  const isGenerating = summaryStatus === 'processing' || summaryStatus === 'summarizing' || summaryStatus === 'regenerating';

  return (
    <TooltipProvider>
      <ButtonGroup>
        {/* Generate Summary dropdown or Stop button */}
        {isGenerating ? (
          <Tooltip>
            <TooltipTrigger asChild>
              <Button
                variant="ghost"
                size="icon"
                className="bg-gradient-to-r from-red-50 to-orange-50 hover:from-red-100 hover:to-orange-100"
                onClick={() => {
                  Analytics.trackButtonClick('stop_summary_generation', 'meeting_details');
                  onStopGeneration();
                }}
                aria-label="Stop summary generation"
              >
                <Square size={18} fill="currentColor" />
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
                    className="bg-gradient-to-r from-blue-50 to-purple-50 hover:from-blue-100 hover:to-purple-100 gap-1.5"
                    disabled={isCheckingModels || isModelConfigLoading}
                    aria-label="Generate AI Summary"
                  >
                    {isCheckingModels || isModelConfigLoading ? (
                      <Loader2 className="animate-spin" size={18} />
                    ) : (
                      <Sparkles size={18} />
                    )}
                    <span>Generate Summary</span>
                    <ChevronDown size={14} className="text-gray-400" />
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
                <GitMerge className="h-4 w-4" />
                Merge Summary
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() => {
                  Analytics.trackButtonClick('generate_summary_insert_below', 'meeting_details');
                  generate('insert-below');
                }}
                title="Keeps your notes and adds the AI summary below them"
              >
                <ArrowDownToLine className="h-4 w-4" />
                Insert Summary Below
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        )}

        {languageSlot}

        {/* Settings button */}
        <Dialog open={settingsDialogOpen} onOpenChange={setSettingsDialogOpen}>
          <Tooltip>
            <TooltipTrigger asChild>
              <DialogTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label="Summary Settings"
                >
                  <Settings />
                </Button>
              </DialogTrigger>
            </TooltipTrigger>
            <TooltipContent>
              <p>Summary Settings</p>
            </TooltipContent>
          </Tooltip>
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

        {/* Template selector dropdown */}
        {availableTemplates.length > 0 && (
          <DropdownMenu>
            <Tooltip>
              <TooltipTrigger asChild>
                <DropdownMenuTrigger asChild>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label="Select summary template"
                  >
                    <FileText />
                  </Button>
                </DropdownMenuTrigger>
              </TooltipTrigger>
              <TooltipContent>
                <p>Select summary template</p>
              </TooltipContent>
            </Tooltip>
            <DropdownMenuContent align="end">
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

            </DropdownMenuContent>
          </DropdownMenu>
        )}
      </ButtonGroup>
    </TooltipProvider>
  );
}
