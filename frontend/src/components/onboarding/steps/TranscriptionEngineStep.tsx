import React, { useEffect, useState } from 'react';
import { Check, Cpu, Zap } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { OnboardingContainer } from '../OnboardingContainer';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { cn } from '@/lib/utils';

type TranscriptProvider = 'parakeet' | 'localWhisper';

export function TranscriptionEngineStep() {
  const {
    goNext,
    recommendedTranscriptProvider,
    selectedTranscriptProvider,
    setSelectedTranscriptProvider,
  } = useOnboarding();
  const [isMac, setIsMac] = useState(false);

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

  // Default the selection to the system recommendation once it's known
  useEffect(() => {
    if (!selectedTranscriptProvider && recommendedTranscriptProvider) {
      setSelectedTranscriptProvider(recommendedTranscriptProvider);
    }
  }, [recommendedTranscriptProvider, selectedTranscriptProvider, setSelectedTranscriptProvider]);

  const activeProvider = selectedTranscriptProvider || recommendedTranscriptProvider || 'parakeet';

  const options: Array<{
    provider: TranscriptProvider;
    title: string;
    description: string;
    size: string;
    icon: React.ReactNode;
  }> = [
    {
      provider: 'parakeet',
      title: 'Parakeet',
      description: 'Fast, real-time transcription that runs well on any hardware, including CPU-only machines.',
      size: '~670 MB',
      icon: <Zap className="w-5 h-5 text-gray-600" />,
    },
    {
      provider: 'localWhisper',
      title: 'Local Whisper (large-v3-turbo)',
      description: 'The most accurate transcription available, but needs a GPU (Mac or Windows with CUDA) to run smoothly.',
      size: '~1.6 GB',
      icon: <Cpu className="w-5 h-5 text-gray-600" />,
    },
  ];

  const handleContinue = () => {
    if (!selectedTranscriptProvider) {
      setSelectedTranscriptProvider(activeProvider);
    }
    goNext();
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
          {options.map((option) => {
            const isSelected = activeProvider === option.provider;
            const isRecommended = recommendedTranscriptProvider === option.provider;

            return (
              <button
                key={option.provider}
                type="button"
                onClick={() => setSelectedTranscriptProvider(option.provider)}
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
                        {isRecommended && (
                          <span className="text-xs font-medium text-green-700 bg-green-100 rounded-full px-2 py-0.5">
                            Recommended
                          </span>
                        )}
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
            );
          })}
        </div>

        <div className="w-full max-w-xs">
          <Button
            onClick={handleContinue}
            className="w-full h-11 bg-gray-900 hover:bg-gray-800 text-white"
          >
            Continue
          </Button>
        </div>
      </div>
    </OnboardingContainer>
  );
}
