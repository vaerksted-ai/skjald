import React, { useEffect, useState } from 'react';
import { Check, Cpu, Zap } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription } from '@/components/ui/dialog';
import { OnboardingContainer } from '../OnboardingContainer';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { cn } from '@/lib/utils';
import { DEFAULT_PARAKEET_MODEL, DEFAULT_WHISPER_MODEL } from '@/constants/modelDefaults';

type TranscriptProvider = 'parakeet' | 'localWhisper';

interface EngineOption {
  provider: TranscriptProvider;
  model: string;
  title: string;
  description: string;
  size: string;
  icon: React.ReactNode;
}

const ADVANCED_OPTIONS: EngineOption[] = [
  {
    provider: 'localWhisper',
    model: DEFAULT_WHISPER_MODEL,
    title: 'Local Whisper (large-v3-turbo)',
    description: 'The most accurate transcription available, running fully on your device.',
    size: '~1.6 GB',
    icon: <Cpu className="w-5 h-5 text-muted-foreground" />,
  },
  {
    provider: 'parakeet',
    model: DEFAULT_PARAKEET_MODEL,
    title: 'Parakeet',
    description: 'Fast, real-time transcription that runs well on any hardware, including CPU-only machines.',
    size: '~670 MB',
    icon: <Zap className="w-5 h-5 text-muted-foreground" />,
  },
  {
    provider: 'localWhisper',
    model: 'large-v3',
    title: 'Local Whisper (large-v3)',
    description: 'Full-precision, highest possible accuracy. Slower and larger than the default.',
    size: '~2.9 GB',
    icon: <Cpu className="w-5 h-5 text-muted-foreground" />,
  },
  {
    provider: 'localWhisper',
    model: 'medium-q5_0',
    title: 'Local Whisper (medium)',
    description: 'Balanced accuracy and speed, with a smaller download.',
    size: '~514 MB',
    icon: <Cpu className="w-5 h-5 text-muted-foreground" />,
  },
  {
    provider: 'localWhisper',
    model: 'small',
    title: 'Local Whisper (small)',
    description: 'Fastest local option with good quality for quick transcription.',
    size: '~466 MB',
    icon: <Cpu className="w-5 h-5 text-muted-foreground" />,
  },
];

const WHISPER_DEFAULT_OPTION: EngineOption = {
  provider: 'localWhisper',
  title: 'Local Whisper (large-v3-turbo)',
  description: 'The default option. The most accurate transcription available, running fully on your device.',
  size: '~1.6 GB',
  icon: <Cpu className="w-5 h-5 text-muted-foreground" />,
  model: DEFAULT_WHISPER_MODEL,
};

const PARAKEET_DEFAULT_OPTION: EngineOption = {
  provider: 'parakeet',
  title: 'Parakeet',
  description: 'The default option. Fast, real-time transcription that runs well on any hardware, including CPU-only machines.',
  size: '~670 MB',
  icon: <Zap className="w-5 h-5 text-muted-foreground" />,
  model: DEFAULT_PARAKEET_MODEL,
};

export function TranscriptionEngineStep() {
  const {
    goNext,
    selectedTranscriptProvider,
    selectedTranscriptModel,
    setSelectedTranscriptProvider,
    recommendedTranscriptProvider,
    recommendedTranscriptModel,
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

  // Default the selection to this platform's recommended engine (Parakeet on iOS,
  // Local Whisper large-v3-turbo everywhere else with a GPU).
  useEffect(() => {
    if (!selectedTranscriptProvider && recommendedTranscriptProvider) {
      setSelectedTranscriptProvider(recommendedTranscriptProvider, recommendedTranscriptModel || undefined);
    }
  }, [selectedTranscriptProvider, recommendedTranscriptProvider, recommendedTranscriptModel, setSelectedTranscriptProvider]);

  const defaultOption = recommendedTranscriptProvider === 'parakeet' ? PARAKEET_DEFAULT_OPTION : WHISPER_DEFAULT_OPTION;

  const activeProvider = selectedTranscriptProvider || defaultOption.provider;
  const activeModel = selectedTranscriptModel || defaultOption.model;

  const option: EngineOption = {
    ...defaultOption,
    model: recommendedTranscriptModel || defaultOption.model,
  };

  const isSelected = activeProvider === option.provider && activeModel === option.model;

  const handleContinue = () => {
    if (!selectedTranscriptProvider) {
      setSelectedTranscriptProvider(option.provider, option.model);
    }
    goNext();
  };

  const handleSelectAdvanced = (advancedOption: EngineOption) => {
    setSelectedTranscriptProvider(advancedOption.provider, advancedOption.model);
    setShowAdvanced(false);
  };

  return (
    <OnboardingContainer
      title="Choose Your Transcription Engine"
      description="This is the model that turns speech into text during your meetings. You can change it later in Settings."
      step={3}
      totalSteps={isMac ? 6 : 5}
    >
      <div className="flex flex-col items-center space-y-6">
        <div className="w-full max-w-lg space-y-4">
          <button
            type="button"
            onClick={() => setSelectedTranscriptProvider(option.provider, option.model)}
            className={cn(
              'w-full text-left bg-card rounded-xl border p-5 transition-colors',
              isSelected ? 'border-primary ring-1 ring-primary' : 'border-border hover:border-muted-foreground'
            )}
          >
            <div className="flex items-start justify-between gap-4">
              <div className="flex items-start gap-3">
                <div className="w-10 h-10 rounded-full bg-muted flex items-center justify-center flex-shrink-0">
                  {option.icon}
                </div>
                <div>
                  <h3 className="font-medium text-foreground flex items-center gap-2">
                    {option.title}
                  </h3>
                  <p className="text-sm text-muted-foreground mt-1">{option.description}</p>
                  <p className="text-xs text-muted-foreground mt-1">{option.size}</p>
                </div>
              </div>
              <div
                className={cn(
                  'w-6 h-6 rounded-full border flex items-center justify-center flex-shrink-0',
                  isSelected ? 'bg-primary border-primary' : 'border-border'
                )}
              >
                {isSelected && <Check className="w-4 h-4 text-primary-foreground" />}
              </div>
            </div>
          </button>
        </div>

        <div className="w-full max-w-xs space-y-3">
          <Button
            onClick={handleContinue}
            className="w-full h-11 bg-primary hover:bg-primary/90 text-primary-foreground"
          >
            Continue
          </Button>
          <button
            type="button"
            onClick={() => setShowAdvanced(true)}
            className="w-full text-center text-sm text-muted-foreground hover:text-foreground underline underline-offset-2"
          >
            Advanced: choose a different model
          </button>
        </div>
      </div>

      <Dialog open={showAdvanced} onOpenChange={setShowAdvanced}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>Choose a different transcription model</DialogTitle>
            <DialogDescription>
              These trade off speed, accuracy, and download size. You can change this later in Settings.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3 max-h-[60vh] overflow-y-auto pr-1">
            {ADVANCED_OPTIONS.map((advancedOption) => {
              const isAdvancedSelected =
                activeProvider === advancedOption.provider && activeModel === advancedOption.model;

              return (
                <button
                  key={`${advancedOption.provider}-${advancedOption.model}`}
                  type="button"
                  onClick={() => handleSelectAdvanced(advancedOption)}
                  className={cn(
                    'w-full text-left bg-card rounded-xl border p-4 transition-colors',
                    isAdvancedSelected ? 'border-primary ring-1 ring-primary' : 'border-border hover:border-muted-foreground'
                  )}
                >
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex items-start gap-3">
                      <div className="w-9 h-9 rounded-full bg-muted flex items-center justify-center flex-shrink-0">
                        {advancedOption.icon}
                      </div>
                      <div>
                        <h3 className="font-medium text-foreground">{advancedOption.title}</h3>
                        <p className="text-sm text-muted-foreground mt-1">{advancedOption.description}</p>
                        <p className="text-xs text-muted-foreground mt-1">{advancedOption.size}</p>
                      </div>
                    </div>
                    <div
                      className={cn(
                        'w-6 h-6 rounded-full border flex items-center justify-center flex-shrink-0',
                        isAdvancedSelected ? 'bg-primary border-primary' : 'border-border'
                      )}
                    >
                      {isAdvancedSelected && <Check className="w-4 h-4 text-primary-foreground" />}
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
