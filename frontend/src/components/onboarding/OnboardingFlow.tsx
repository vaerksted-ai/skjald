import React, { useEffect } from 'react';
import { useOnboarding } from '@/contexts/OnboardingContext';
import {
  WelcomeStep,
  PermissionsStep,
  DownloadProgressStep,
  SetupOverviewStep,
  TranscriptionEngineStep,
  SummaryModelStep,
} from './steps';

interface OnboardingFlowProps {
  onComplete: () => void;
}

export function OnboardingFlow({ onComplete }: OnboardingFlowProps) {
  const { currentStep } = useOnboarding();
  const [isMac, setIsMac] = React.useState(false);

  useEffect(() => {
    // Check if running on macOS
    const checkPlatform = async () => {
      try {
        // Dynamic import to avoid SSR issues if any
        const { platform } = await import('@tauri-apps/plugin-os');
        setIsMac(platform() === 'macos');
      } catch (e) {
        console.error('Failed to detect platform:', e);
        // Fallback
        setIsMac(navigator.userAgent.includes('Mac'));
      }
    };
    checkPlatform();
  }, []);

  // Onboarding Flow (System-Recommended Models):
  // Step 1: Welcome - Introduce Skjald features
  // Step 2: Setup Overview - Database initialization + show recommended downloads
  // Step 3: Transcription Engine - Choose Parakeet or Local Whisper (auto-selected based on platform/GPU)
  // Step 4: Summary Model - Choose a local summary model, or skip and configure later in Settings
  // Step 5: Download Progress - Download the selected transcription engine + Summary Model (if not skipped)
  // Step 6: Permissions - Request mic + system audio (macOS only)

  return (
    <div className="onboarding-flow">
      {currentStep === 1 && <WelcomeStep />}
      {currentStep === 2 && <SetupOverviewStep />}
      {currentStep === 3 && <TranscriptionEngineStep />}
      {currentStep === 4 && <SummaryModelStep />}
      {currentStep === 5 && <DownloadProgressStep />}
      {currentStep === 6 && isMac && <PermissionsStep />}
    </div>
  );
}
