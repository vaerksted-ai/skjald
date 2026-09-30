import React, { useState } from 'react';
import { useOnboarding } from '@/contexts/OnboardingContext';
import { deviceKindNow } from '@/hooks/usePlatform';
import { firstRunStep } from '@/lib/firstRun';
import { OnboardingContainer } from './OnboardingContainer';
import { InstallStep, WelcomeStep } from './steps';

interface OnboardingFlowProps {
  onComplete: () => void;
}

/**
 * First run, in the order the design gives it: say what Skjald is and ask for the microphone
 * (on a Mac also for call audio), then fetch the models. Finishing reloads the app, which
 * then finds onboarding complete, so `onComplete` has nothing left to do here.
 */
export function OnboardingFlow(_props: OnboardingFlowProps) {
  const { currentStep } = useOnboarding();
  // Rendered only after the layout has asked the core whether onboarding is done, so on the client.
  const [device] = useState(deviceKindNow);

  return (
    <OnboardingContainer device={device}>
      {firstRunStep(currentStep) === 'welcome' ? <WelcomeStep device={device} /> : <InstallStep device={device} />}
    </OnboardingContainer>
  );
}
