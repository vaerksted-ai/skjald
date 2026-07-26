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
    description: 'The default option. The most accurate transcription available, running fully on your device.',
    size: '~1.6 GB',
    icon: <Cpu className="w-5 h-5 text-gray-600" />,
  },
  {
    provider: 'parakeet',
    model: DEFAULT_PARAKEET_MODEL,
    title: 'Parakeet',
    description: 'Fast, real-time transcription that runs well on any hardware, including CPU-only machines.',
    size: '~670 MB',
    icon: <Zap className="w-5 h-5 text-gray-600" />,
  },
  {
    provider: 'localWhisper',
    model: 'large-v3',
    title: 'Local Whisper (large-v3)',
    description: 'Full-precision, highest possible accuracy. Slower and larger than the default.',
    size: '~2.9 GB',
    icon: <Cpu className="w-5 h-5 text-gray-600" />,
  },
  {
    provider: 'localWhisper',
    model: 'medium-q5_0',
    title: 'Local Whisper (medium)',
    description: 'Balanced accuracy and speed, with a smaller download.',
    size: '~514 MB',
    icon: <Cpu className="w-5 h-5 text-gray-600" />,
  },
  {
    provider: 'localWhisper',
    model: 'small',
    title: 'Local Whisper (small)',
    description: 'Fastest local option with good quality for quick transcription.',
    size: '~466 MB',
    icon: <Cpu className="w-5 h-5 text-gray-600" />,
  },
];

export function TranscriptionEngineStep() {
  const {
    goNext,
    selectedTranscriptProvider,
    selectedTranscriptModel,
    setSelectedTranscriptProvider,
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

  // Default the selection to Local Whisper, our recommended engine for everyone.
  useEffect(() => {
    if (!selectedTranscriptProvider) {
      setSelectedTranscriptProvider('localWhisper');
    }
  }, [selectedTranscriptProvider, setSelectedTranscriptProvider]);

  const activeProvider = selectedTranscriptProvider || 'localWhisper';
  const activeModel = selectedTranscriptModel || DEFAULT_WHISPER_MODEL;

  const option: EngineOption = {
    provider: 'localWhisper',
    title: 'Local Whisper (large-v3-turbo)',
    description: 'The most accurate transcription available, running fully on your device.',
    size: '~1.6 GB',
    icon: <Cpu className="w-5 h-5 text-gray-600" />,
    model: DEFAULT_WHISPER_MODEL,
  };

  const isSelected = activeProvider === option.provider && activeModel === option.model;

  const handleContinue = () => {
    if (!selectedTranscriptProvider) {
      setSelectedTranscriptProvider('localWhisper');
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
      totalSteps={isMac ? 5 : 4}
    >
      <div className="flex flex-col items-center space-y-6">
        <div className="w-full max-w-lg space-y-4">
          <button
            type="button"
            onClick={() => setSelectedTranscriptProvider(option.provider, option.model)}
            className={cn(
              'w-full text-left bg-white rounded-xl border p-5 transition-colors',
              isSelected ? 'border-gray-900 ring-1 ring-gray-900' : 'border-gray-200 hover:border-gray-400'
            )}
          >
            <div className="flex items-start justify-between gap-4">
              <div className="flex items-start gap-3">
                <div className="w-10 h-10 rounded-full bg-gray-100 flex items-center justify-center flex-shrink-0">
                  {option.icon}
                </div>
                <div>
                  <h3 className="font-medium text-gray-900 flex items-center gap-2">
                    {option.title}
                  </h3>
                  <p className="text-sm text-gray-500 mt-1">{option.description}</p>
                  <p className="text-xs text-gray-400 mt-1">{option.size}</p>
                </div>
              </div>
              <div
                className={cn(
                  'w-6 h-6 rounded-full border flex items-center justify-center flex-shrink-0',
                  isSelected ? 'bg-gray-900 border-gray-900' : 'border-gray-300'
                )}
              >
                {isSelected && <Check className="w-4 h-4 text-white" />}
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
                    'w-full text-left bg-white rounded-xl border p-4 transition-colors',
                    isAdvancedSelected ? 'border-gray-900 ring-1 ring-gray-900' : 'border-gray-200 hover:border-gray-400'
                  )}
                >
                  <div className="flex items-start justify-between gap-4">
                    <div className="flex items-start gap-3">
                      <div className="w-9 h-9 rounded-full bg-gray-100 flex items-center justify-center flex-shrink-0">
                        {advancedOption.icon}
                      </div>
                      <div>
                        <h3 className="font-medium text-gray-900">{advancedOption.title}</h3>
                        <p className="text-sm text-gray-500 mt-1">{advancedOption.description}</p>
                        <p className="text-xs text-gray-400 mt-1">{advancedOption.size}</p>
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
