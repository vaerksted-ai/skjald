'use client';

import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { processOnService, type ProcessOnSetting } from '@/services/processOnService';
import { watchService } from '@/services/watchService';
import { NO_WATCH, watchStatusDetail, watchStatusValue, type WatchSettings, type WatchStatus } from '@/lib/watch';
import { SettingsCard, SettingsNote, SwitchRow, ValueRow } from '../rows';

/**
 * Settings > Apple Watch (prototype, Settings > Devices > Apple Watch): Status, Meeting
 * reminders, Upload from the watch, Action button. Register it in `model.ts` as the group
 * "Apple Watch" under Devices and show it only when `showWatchSection(status)`.
 *
 * - Status: paired / installed / in range, and how many recordings wait (the watch records and
 *   queues; it never transcribes).
 * - Meeting reminders: "Show on Apple Watch". The phone still decides whether a reminder exists
 *   (Meeting reminders and Calendar on); this only lets the watch show it.
 * - Upload from the watch: with Process on Cloud, a watch with Wi-Fi or cellular uploads
 *   without the phone. Saved now, takes effect once cloud processing exists.
 * - Action button: Apple Watch Ultra. Assigned on the watch, so this row only says what to pick.
 */
export function AppleWatchPage() {
  const [status, setStatus] = useState<WatchStatus>(NO_WATCH);
  const [settings, setSettings] = useState<WatchSettings | null>(null);
  const [processOn, setProcessOn] = useState<ProcessOnSetting | null>(null);

  useEffect(() => {
    let cancelled = false;
    const refresh = () =>
      watchService.status().then((value) => !cancelled && setStatus(value));
    refresh();
    // In range and the queue change while the page is open.
    const timer = window.setInterval(refresh, 5000);
    watchService
      .getSettings()
      .then((value) => !cancelled && setSettings(value))
      .catch((error) => console.error('Failed to read the Apple Watch settings:', error));
    processOnService
      .get()
      .then((value) => !cancelled && setProcessOn(value))
      .catch(() => {});
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, []);

  const change = useCallback(
    async (patch: Partial<WatchSettings>) => {
      if (!settings) return;
      const previous = settings;
      const next = { ...settings, ...patch };
      setSettings(next);
      try {
        setSettings(await watchService.setSettings(next));
      } catch (error) {
        console.error('Failed to save the Apple Watch settings:', error);
        setSettings(previous);
        toast.error('Could not change the Apple Watch setting', {
          description: error instanceof Error ? error.message : String(error),
        });
      }
    },
    [settings],
  );

  const cloudOn = processOn?.effective === 'cloud';

  return (
    <>
      <SettingsCard title="Apple Watch">
        <ValueRow title="Status" description={watchStatusDetail(status)} value={watchStatusValue(status)} />
        <SwitchRow
          title="Meeting reminders"
          description="Shows the Calendar reminder on the watch. Timing is set in Notifications."
          checked={settings?.showReminders ?? true}
          onCheckedChange={(checked) => void change({ showReminders: checked })}
          disabled={settings === null}
        />
        <SwitchRow
          title="Upload from the watch"
          description="With cloud processing on, Wi-Fi or cellular uploads without the phone."
          checked={settings?.uploadFromWatch ?? false}
          onCheckedChange={(checked) => void change({ uploadFromWatch: checked })}
          disabled={settings === null}
        />
        <ValueRow title="Action button" description="Starts recording from any screen." value="Skjald" />
      </SettingsCard>
      {settings?.uploadFromWatch && !cloudOn && (
        <SettingsNote>
          Process on is Device, so recordings go to this phone. Upload from the watch applies once Process on is Cloud.
        </SettingsNote>
      )}
      <SettingsNote>
        The watch only records. Transcription and the write-up happen on this phone, or in the cloud when Process on is Cloud.
        For the Action button, choose Skjald under Action Button in the Watch app on this phone (Apple Watch Ultra).
      </SettingsNote>
    </>
  );
}
