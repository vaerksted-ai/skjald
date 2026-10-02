'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { canUseCloud } from '@/lib/cloudState';
import { cloudDevEnabled, cloudService, errorMessage, useCloudStatus } from '@/services/cloudService';
import { CloudSignInRows } from './CloudSignInRows';
import { processOnService, type ProcessOn, type ProcessOnSetting } from '@/services/processOnService';
import { usePaywall, usePlan } from '../plan/PlanProvider';
import { RadioListRows, SettingsCard, SettingsIntro, SettingsNote } from '../rows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

/**
 * Settings > Process on (prototype Settings root: "Process on (Device / Cloud; Cloud requires
 * the paid plan)"), behind `ENABLE_SKJALD_CLOUD` like the Skjald Cloud row it sits under.
 *
 * Device is the default. Choosing Cloud while signed out opens the sign-in rows here (Apple on
 * iPhone and iPad, an emailed code everywhere), then saves the choice when there is a plan or
 * free words left; otherwise the plan card opens. A failed
 * connect or save leaves the radio where it was and says so. Nothing is uploaded from here.
 */
export function ProcessOnPage() {
  const { device } = useSettingsNav();
  const { plan } = usePlan();
  const paywall = usePaywall();
  const [setting, setSetting] = useState<ProcessOnSetting | null>(null);
  const [askedForCloud, setAskedForCloud] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [signingIn, setSigningIn] = useState(false);
  const cloudStatus = useCloudStatus(signingIn);
  const deviceName = settingsDeviceName(device);
  const onCloudPlan = plan?.plan === 'cloud';

  useEffect(() => {
    let cancelled = false;
    processOnService
      .get()
      .then((value) => !cancelled && setSetting(value))
      .catch((error) => console.error('Failed to read where processing happens:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  const choose = useCallback(
    async (mode: ProcessOn) => {
      if (mode === 'cloud') {
        // Cloud needs an account (words and plan belong to it): signed out opens the sign-in
        // rows right here instead of connecting silently. A trial, the plan or a beta key lets
        // Cloud be chosen; otherwise the plan card opens.
        setConnecting(true);
        try {
          const status = await cloudService.status();
          if (!status.signedIn) {
            setSigningIn(true);
            return;
          }
          const allowed = onCloudPlan || canUseCloud(status) || cloudDevEnabled();
          if (!allowed) {
            setAskedForCloud(true);
            return;
          }
        } catch (error) {
          console.error('Failed to read Skjald Cloud:', error);
          toast.error('Could not reach Skjald Cloud', { description: errorMessage(error) });
          return;
        } finally {
          setConnecting(false);
        }
        setSigningIn(false);
      }
      try {
        setSetting(await processOnService.set(mode));
      } catch (error) {
        console.error('Failed to save where processing happens:', error);
        toast.error('Could not change where processing happens', {
          description: error instanceof Error ? error.message : String(error),
        });
      }
    },
    [onCloudPlan, setting],
  );

  return (
    <>
      <SettingsIntro>
        Choose where the recording is turned into a transcript and an outcome. Device keeps everything on this {deviceName}.
      </SettingsIntro>
      {askedForCloud && !onCloudPlan && (
        <div className="mb-4 flex items-center gap-3.5 rounded-[14px] border border-[color:var(--cyan-bd)] bg-[color:var(--cyan-fill)] px-4 py-3.5">
          <p className="min-w-0 flex-1 text-[14px] leading-[1.45] text-fg [text-wrap:pretty]">
            Cloud processing is part of Skjald Cloud.
          </p>
          <button
            type="button"
            onClick={() => paywall.open('plan')}
            className="press relative h-[34px] shrink-0 rounded-full bg-sunset px-[18px] text-[13px] font-semibold text-on-sunset before:absolute before:inset-x-0 before:-inset-y-[5px] before:content-[''] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            Start
          </button>
        </div>
      )}
      <RadioListRows
        label="Process on"
        value={setting?.chosen}
        onValueChange={(value) => void choose(value as ProcessOn)}
        disabled={setting === null || connecting}
        options={[
          {
            value: 'device',
            label: 'Device',
            description: `Transcription and the outcome run on this ${deviceName}. The audio never leaves it.`,
          },
          {
            value: 'cloud',
            label: 'Cloud',
            description: onCloudPlan
              ? 'The audio is uploaded, processed on the same infrastructure as Maskin and removed. The transcript and outcome come back as text.'
              : 'Needs Skjald Cloud. The audio is uploaded, processed and removed.',
          },
        ]}
      />
      {connecting && <SettingsNote className="mt-3">Checking Skjald Cloud…</SettingsNote>}
      {signingIn && (
        <div className="mt-6">
          <SettingsCard
            title="Sign in to use Cloud"
            description="Cloud processing belongs to your Skjald account. Sign in, and Cloud is chosen for you."
          >
            <CloudSignInRows
              cloud={cloudStatus}
              device={device}
              onSignedIn={() => {
                setSigningIn(false);
                void choose('cloud');
              }}
            />
          </SettingsCard>
        </div>
      )}
    </>
  );
}
