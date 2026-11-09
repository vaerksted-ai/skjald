'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { RadioGroup } from 'radix-ui';
import { Check, RefreshCw } from 'lucide-react';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import Analytics from '@/lib/analytics';
import {
  deviceMetadata,
  devicesFor,
  deviceValue,
  selectedDeviceLabel,
  withoutMissingDevices,
  type AudioDevice,
  type DeviceRole,
} from '@/lib/audioDevices';
import { recordingPreferencesService } from '@/services/recordingPreferencesService';
import { cn } from '@/lib/utils';
import { ValueRow } from '../rows';
import { SettingsDialog } from './SettingsDialog';

/** Radix radio values are strings, so the system default is this stand-in. */
const DEFAULT_CHOICE = '__default__';

const COPY: Record<DeviceRole, { title: string; description: string; none: string; defaultLabel: string }> = {
  microphone: {
    title: 'Microphone',
    description: 'Skjald records your voice and the room from this microphone.',
    none: 'No microphone found.',
    defaultLabel: 'Default microphone',
  },
  system: {
    title: 'System audio',
    description: 'The output Skjald records call audio from.',
    none: 'No system audio device found.',
    defaultLabel: 'Default system audio',
  },
};

/**
 * A device choice: the row shows the chosen device, and opens a list of what is connected.
 * The choice is stored with the recording preferences and handed to the next recording
 * (ConfigContext.selectedDevices). It is locked while recording, because a device changed
 * mid-meeting is not picked up.
 */
export function AudioDeviceRow({ role }: { role: DeviceRole }) {
  const { selectedDevices, setSelectedDevices } = useConfig();
  const { isRecording } = useRecordingState();
  const [devices, setDevices] = useState<AudioDevice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [open, setOpen] = useState(false);

  const copy = COPY[role];
  const field = role === 'microphone' ? 'micDevice' : 'systemDevice';
  const chosen = selectedDevices[field];

  const loadDevices = useCallback(async () => {
    try {
      setError(null);
      setDevices(await invoke<AudioDevice[]>('get_audio_devices'));
    } catch (loadError) {
      console.error('Failed to fetch audio devices:', loadError);
      setError('Could not list audio devices. Check your system audio settings.');
    }
  }, []);

  useEffect(() => {
    void loadDevices();
  }, [loadDevices]);

  const choose = useCallback(
    async (value: string | null) => {
      const previous = selectedDevices;
      setSelectedDevices({ ...selectedDevices, [field]: value });
      try {
        await recordingPreferencesService.update(
          role === 'microphone' ? { preferred_mic_device: value } : { preferred_system_device: value },
        );
      } catch (saveError) {
        console.error('Failed to save recording preferences:', saveError);
        setSelectedDevices(previous);
        toast.error('Could not save the device choice', {
          description: saveError instanceof Error ? saveError.message : String(saveError),
        });
      }
    },
    [field, role, selectedDevices, setSelectedDevices],
  );

  // A chosen device that has gone (AirPods put away) is forgotten, so the next start does
  // not ask for a name the core cannot open. Never while recording: that device is in use.
  useEffect(() => {
    if (!devices || isRecording) return;
    const kept = withoutMissingDevices(selectedDevices, devices);
    if (kept[field] !== selectedDevices[field]) {
      console.warn(`[settings] The chosen ${role} is not connected, using the default`);
      void choose(null);
    }
  }, [devices, isRecording, selectedDevices, field, role, choose]);

  const pick = (choice: string) => {
    const value = choice === DEFAULT_CHOICE ? null : choice;
    void choose(value);
    const meta = deviceMetadata(value ?? 'default');
    const event =
      role === 'microphone'
        ? Analytics.track('microphone_selected', {
            device_category: meta.category,
            is_bluetooth: meta.isBluetooth.toString(),
            has_system_audio: (!!selectedDevices.systemDevice).toString(),
          })
        : Analytics.track('system_audio_selected', {
            device_category: meta.category,
            is_bluetooth: meta.isBluetooth.toString(),
            has_microphone: (!!selectedDevices.micDevice).toString(),
          });
    event.catch((trackError) => console.error('Failed to track device selection:', trackError));
    setOpen(false);
  };

  const refresh = async () => {
    setRefreshing(true);
    await loadDevices();
    setRefreshing(false);
  };

  const available = devicesFor(role, devices ?? []);
  const itemClass =
    'flex min-h-11 w-full items-center gap-3 px-3.5 py-2.5 text-left text-[0.9062rem] font-semibold text-ink transition-colors hover:bg-lift/60 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring disabled:opacity-50';

  return (
    <>
      <ValueRow
        title={copy.title}
        description={role === 'system' ? copy.description : undefined}
        value={selectedDeviceLabel(role, chosen, devices ?? [])}
        onPress={() => setOpen(true)}
      />
      <SettingsDialog open={open} onOpenChange={setOpen} title={copy.title} description={copy.description}>
        {isRecording && (
          <p role="status" className="mb-3 rounded-[12px] bg-lift px-3.5 py-2.5 text-[0.8125rem] leading-snug text-ink-secondary">
            Devices are locked while a recording is running. Stop it to change them.
          </p>
        )}
        {error && (
          <p role="alert" className="mb-3 text-[0.8125rem] leading-snug text-signal">
            {error}
          </p>
        )}
        <RadioGroup.Root
          aria-label={copy.title}
          value={chosen ?? DEFAULT_CHOICE}
          onValueChange={pick}
          disabled={isRecording}
          className="divide-y divide-ink/10 overflow-hidden rounded-card border-[0.5px] border-ink/[0.14]"
        >
          <RadioGroup.Item value={DEFAULT_CHOICE} className={itemClass}>
            <span className="min-w-0 flex-1">{copy.defaultLabel}</span>
            <RadioGroup.Indicator>
              <Check aria-hidden className="h-4 w-4 text-accent" strokeWidth={2.4} />
            </RadioGroup.Indicator>
          </RadioGroup.Item>
          {available.map((device) => (
            <RadioGroup.Item key={deviceValue(device)} value={deviceValue(device)} className={itemClass}>
              <span className="min-w-0 flex-1 break-words">{device.name}</span>
              <RadioGroup.Indicator>
                <Check aria-hidden className="h-4 w-4 text-accent" strokeWidth={2.4} />
              </RadioGroup.Indicator>
            </RadioGroup.Item>
          ))}
        </RadioGroup.Root>
        {devices && available.length === 0 && <p className="mt-2 text-[0.8125rem] text-ink-secondary">{copy.none}</p>}
        <div className="mt-4 flex items-center justify-between gap-3">
          <button
            type="button"
            onClick={refresh}
            disabled={refreshing || isRecording}
            className="press relative flex min-h-11 items-center gap-2 rounded-[10px] px-2 text-[0.8438rem] font-semibold text-accent transition-colors hover:text-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
          >
            <RefreshCw aria-hidden className={cn('h-3.5 w-3.5', refreshing && 'animate-spin')} strokeWidth={2.2} />
            Refresh
          </button>
          <button
            type="button"
            onClick={() => setOpen(false)}
            className="press min-h-11 rounded-[12px] bg-ink px-[22px] text-[0.875rem] font-semibold text-paper transition-colors hover:bg-ink/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
          >
            Done
          </button>
        </div>
      </SettingsDialog>
    </>
  );
}
