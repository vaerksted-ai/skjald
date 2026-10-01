'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { processOnService, type ProcessOn, type ProcessOnSetting } from '@/services/processOnService';
import { usePaywall, usePlan } from '../plan/PlanProvider';
import { RadioListRows, SettingsIntro, SettingsNote } from '../rows';
import { settingsDeviceName } from '../model';
import { useSettingsNav } from '../nav';

/** Shown when the plan is bought but the cloud service has no client yet (Rust: `BACKEND_AVAILABLE`). */
const CLOUD_PROCESSING_NOT_AVAILABLE = 'Cloud processing is not available yet. Everything is still processed on this device.';

/**
 * Settings > Process on (prototype Settings root: "Process on (Device / Cloud; Cloud requires
 * the paid plan)"), behind `ENABLE_SKJALD_CLOUD` like the Skjald Cloud row it sits under.
 *
 * Device is the default and the only mode that runs today. Choosing Cloud without the plan
 * opens the paywall instead of saving; with the plan, it is saved only when the core says the
 * cloud service can be reached (`available`). The core refuses otherwise, and a failed save puts
 * the radio back and says so. Nothing is uploaded from here: this only records the choice.
 */
export function ProcessOnPage() {
  const { device } = useSettingsNav();
  const { plan } = usePlan();
  const paywall = usePaywall();
  const [setting, setSetting] = useState<ProcessOnSetting | null>(null);
  const [askedForCloud, setAskedForCloud] = useState(false);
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
      if (mode === 'cloud' && !onCloudPlan) {
        setAskedForCloud(true);
        return;
      }
      if (mode === 'cloud' && setting && !setting.available) {
        toast.error(CLOUD_PROCESSING_NOT_AVAILABLE);
        return;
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
        disabled={setting === null}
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
      {onCloudPlan && setting && !setting.available && (
        <SettingsNote className="mt-3 text-pink">{CLOUD_PROCESSING_NOT_AVAILABLE}</SettingsNote>
      )}
    </>
  );
}
