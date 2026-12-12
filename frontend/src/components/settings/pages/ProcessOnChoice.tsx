'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { canUseCloud } from '@/lib/cloudState';
import { cloudDevEnabled, cloudService, errorMessage } from '@/services/cloudService';
import { processOnService, type ProcessOn, type ProcessOnSetting } from '@/services/processOnService';
import { usePlan } from '../plan/PlanProvider';
import { RadioListRows } from '../rows';
import { settingsDeviceName, settingsFeature } from '../model';
import { MAC_CLOUD_COPY } from '../plan';
import { useSettingsNav } from '../nav';

/**
 * The Device / Cloud choice on Settings > Skjald Cloud, shown once signed in (the page puts the
 * sign-in rows first). Device is the default. Cloud is saved when there is a plan, a trial or a beta
 * key; otherwise it says to choose a plan on the page. A failed save leaves the radio where it was and says so.
 * Nothing is uploaded from here.
 */
export function ProcessOnChoice() {
  const { device } = useSettingsNav();
  const { plan } = usePlan();
  const [setting, setSetting] = useState<ProcessOnSetting | null>(null);
  const [checking, setChecking] = useState(false);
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
        setChecking(true);
        try {
          const status = await cloudService.status();
          if (!(onCloudPlan || canUseCloud(status) || cloudDevEnabled())) {
            // Plans are not shown on a Mac, so it must not send the person to them.
            if (settingsFeature('plans', device)) {
              toast('Choose a plan first', { description: 'Cloud needs a plan or free words. The plans are below.' });
            } else {
              toast(MAC_CLOUD_COPY.notAvailable.title, { description: MAC_CLOUD_COPY.notAvailable.description });
            }
            return;
          }
        } catch (error) {
          console.error('Failed to read Skjald Cloud:', error);
          toast.error('Could not reach Skjald Cloud', { description: errorMessage(error) });
          return;
        } finally {
          setChecking(false);
        }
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
    [onCloudPlan, device],
  );

  return (
    <RadioListRows
      label="Process on"
      value={setting?.chosen}
      onValueChange={(value) => void choose(value as ProcessOn)}
      disabled={setting === null || checking}
      options={[
        {
          value: 'device',
          label: 'Device',
          description: `Transcription and the outcome run on this ${deviceName}. The audio never leaves it.`,
        },
        {
          value: 'cloud',
          label: 'Cloud',
          description: 'The audio is uploaded, processed and deleted when transcription ends. The transcript and outcome come back as text.',
        },
      ]}
    />
  );
}
