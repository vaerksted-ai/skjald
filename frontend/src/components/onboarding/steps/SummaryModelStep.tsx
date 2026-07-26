import React, { useEffect, useState } from 'react';
import { Check, Sparkles } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription } from '@/components/ui/dialog';
import { OnboardingContainer } from '../OnboardingContainer';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { cn } from '@/lib/utils';
import { getSummaryModelSizeLabel } from '@/lib/onboarding-summary-model';

interface SummaryModelOption {
  model: string;
  title: string;
  description: string;
}

const SUMMARY_MODEL_OPTIONS: SummaryModelOption[] = [
  {
    model: 'qwen3.5:4b',
    title: 'Qwen 3.5 4B (High Quality)',
    description: 'High-quality model for built-in summaries. The best local option in the current lineup.',
  },
  {
    model: 'qwen3.5:2b',
    title: 'Qwen 3.5 2B (Balanced)',
    description: 'Balanced Qwen 3.5 model. Higher quality with modest local requirements.',
  },
  {
    model: 'gemma3:4b',
    title: 'Gemma 3 4B (Balanced)',
    description: 'Great quality/speed trade-off. Requires ~3.5 GB RAM.',
  },
  {
    model: 'gemma3:1b',
    title: 'Gemma 3 1B (Fast)',
    description: 'Fastest model. Runs on any hardware with ~1 GB RAM. Good for quick summaries.',
  },
];

export function SummaryModelStep() {
  const {
    goNext,
    selectedSummaryModel,
    setSelectedSummaryModel,
    recommendedSummaryModel,
    setSummaryModelSkipped,
  } = useOnboarding();
  const [isMac, setIsMac] = useState(false);
  const [showAdvanced, setShowAdvanced] = useState(false);

  useEffect(() => {
    const checkPlatform = async () => {
      try {
        const { platform } = await import('@tauri-apps/plugin-os');
        setIsMac(platform() === 'macos');
      } catch (e) {
        setIsMac(navigator.userAgent.includes('Mac'));
      }
    };
    checkPlatform();
  }, []);

  const recommendedModel = recommendedSummaryModel || 'qwen3.5:4b';
  const recommendedOption =
    SUMMARY_MODEL_OPTIONS.find((option) => option.model === recommendedModel) || SUMMARY_MODEL_OPTIONS[0];
  const activeModel = selectedSummaryModel || recommendedModel;

  const handleSelectRecommended = () => {
    setSummaryModelSkipped(false);
    setSelectedSummaryModel(recommendedOption.model);
  };

  const handleSelectAdvanced = (option: SummaryModelOption) => {
    setSummaryModelSkipped(false);
    setSelectedSummaryModel(option.model);
    setShowAdvanced(false);
  };

  const handleContinue = () => {
    setSummaryModelSkipped(false);
    if (!selectedSummaryModel) {
      setSelectedSummaryModel(recommendedOption.model);
    }
    goNext();
  };

  const handleSkip = () => {
    setSummaryModelSkipped(true);
    setSelectedSummaryModel('');
    goNext();
  };

  return (
    <OnboardingContainer
      title="Choose Your Summary Model"
      description="This local AI model turns your transcripts into meeting summaries. Entirely optional — you can set it up later in Settings instead."
      step={4}
      totalSteps={isMac ? 6 : 5}
    >
      <div className="flex flex-col items-center space-y-6">
        <div className="w-full max-w-lg space-y-4">
          <button
            type="button"
            onClick={handleSelectRecommended}
            className={cn(
              'w-full text-left bg-white rounded-xl border p-5 transition-colors',
              activeModel === recommendedOption.model
                ? 'border-gray-900 ring-1 ring-gray-900'
                : 'border-gray-200 hover:border-gray-400'
            )}
          >
            <div className="flex items-start justify-between gap-4">
              <div className="flex items-start gap-3">
                <div className="w-10 h-10 rounded-full bg-gray-100 flex items-center justify-center flex-shrink-0">
                  <Sparkles className="w-5 h-5 text-gray-600" />
                </div>
                <div>
                  <h3 className="font-medium text-gray-900">{recommendedOption.title}</h3>
                  <p className="text-sm text-gray-500 mt-1">{recommendedOption.description}</p>
                  <p className="text-xs text-gray-400 mt-1">{getSummaryModelSizeLabel(recommendedOption.model)}</p>
                </div>
              </div>
              <div
                className={cn(
                  'w-6 h-6 rounded-full border flex items-center justify-center flex-shrink-0',
                  activeModel === recommendedOption.model ? 'bg-gray-900 border-gray-900' : 'border-gray-300'
                )}
              >
                {activeModel === recommendedOption.model && <Check className="w-4 h-4 text-white" />}
              </div>
            </div>
          </button>
        </div>

        <div className="w-full max-w-xs space-y-3">
          <Button
            onClick={handleContinue}
            className="w-full h-11 bg-gray-900 hover:bg-gray-800 text-white"
          >
            Continue
          </Button>
          <button
            type="button"
            onClick={() => setShowAdvanced(true)}
            className="w-full text-center text-sm text-gray-500 hover:text-gray-700 underline underline-offset-2"
          >
            Advanced: choose a different model
          </button>
          <button
            type="button"
            onClick={handleSkip}
            className="w-full text-center text-sm text-neutral-500 hover:text-neutral-700 transition-colors"
          >
            Skip for now
          </button>
        </div>
      </div>

      <Dialog open={showAdvanced} onOpenChange={setShowAdvanced}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>Choose a different summary model</DialogTitle>
            <DialogDescription>
              These trade off speed, quality, and download size. You can change this later in Settings.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3 max-h-[60vh] overflow-y-auto pr-1">
            {SUMMARY_MODEL_OPTIONS.map((option) => {
              const isAdvancedSelected = activeModel === option.model;

              return (
                <button
                  key={option.model}
                  type="button"
                  onClick={() => handleSelectAdvanced(option)}
                  className={cn(
                    'w-full text-left bg-white rounded-xl border p-4 transition-colors',
                    isAdvancedSelected ? 'border-gray-900 ring-1 ring-gray-900' : 'border-gray-200 hover:border-gray-400'
                  )}
                >
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex items-start gap-3">
                      <div className="w-9 h-9 rounded-full bg-gray-100 flex items-center justify-center flex-shrink-0">
                        <Sparkles className="w-5 h-5 text-gray-600" />
                      </div>
                      <div>
                        <h3 className="font-medium text-gray-900">{option.title}</h3>
                        <p className="text-sm text-gray-500 mt-1">{option.description}</p>
                        <p className="text-xs text-gray-400 mt-1">{getSummaryModelSizeLabel(option.model)}</p>
                      </div>
                    </div>
                    <div
                      className={cn(
                        'w-6 h-6 rounded-full border flex items-center justify-center flex-shrink-0',
                        isAdvancedSelected ? 'bg-gray-900 border-gray-900' : 'border-gray-300'
                      )}
                    >
                      {isAdvancedSelected && <Check className="w-4 h-4 text-white" />}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        </DialogContent>
      </Dialog>
    </OnboardingContainer>
  );
}
