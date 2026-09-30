'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  disable as disableAutostart,
  enable as enableAutostart,
  isEnabled as isAutostartEnabled,
} from '@tauri-apps/plugin-autostart';
import { toast } from 'sonner';
import { useConfig } from '@/contexts/ConfigContext';
import { usePlatform } from '@/hooks/usePlatform';
import Analytics from '@/lib/analytics';
import { SettingsCard, SwitchRow } from '../rows';
import { settingsDeviceName, settingsFeature } from '../model';
import { useSettingsNav } from '../nav';

interface AppPreferences {
  launch_at_startup: boolean;
  always_show_hud: boolean;
  show_in_dock: boolean;
  auto_add_to_dictionary: boolean;
  auto_detect_meetings: boolean;
}

function failed(what: string, error: unknown) {
  console.error(`Failed to update ${what}:`, error);
  toast.error(`Could not change ${what}`, { description: error instanceof Error ? error.message : String(error) });
}

/**
 * Settings > General.
 *
 * - "Notifications": "Offer to record when a meeting starts" is one switch over two signals
 *   (calendar-time reminders and in-app detection of Zoom, Meet and Teams windows) that both
 *   end in a one-click Record notification; it sets both together. "Tell me when an outcome is
 *   ready" is the notification's own preference (`show_transcription_complete`, which the core
 *   also applies to the outcome-ready notification).
 * - "Start faster", desktop only: "Open at login" follows the OS's real login-item state.
 *   The design's "Record from anywhere" and "Menu bar" rows have no setting in the core (no
 *   global record shortcut exists, and the menu bar icon is always on), so they are not shown.
 * - "On this <device>", desktop only: "Show in Dock" / "Show in taskbar", the existing
 *   preference, which the design does not place.
 */
export function GeneralPage() {
  const { device } = useSettingsNav();
  const platform = usePlatform();
  const { notificationSettings, loadPreferences, updateNotificationSettings } = useConfig();
  const [appPreferences, setAppPreferences] = useState<AppPreferences | null>(null);
  const [launchAtStartup, setLaunchAtStartup] = useState<boolean | null>(null);
  const autostart = settingsFeature('autostart', device);
  const deviceName = settingsDeviceName(device);

  useEffect(() => {
    void loadPreferences();
  }, [loadPreferences]);

  // The stored "launch at startup" is only a copy: the user can change the login item in the
  // OS, so the switch shows the OS's answer and the stored copy is brought in line with it.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const prefs = await invoke<AppPreferences>('get_app_preferences');
        if (cancelled) return;
        setAppPreferences(prefs);
        if (!autostart) return;
        const enabled = await isAutostartEnabled();
        if (cancelled) return;
        setLaunchAtStartup(enabled);
        if (prefs.launch_at_startup !== enabled) {
          const reconciled = { ...prefs, launch_at_startup: enabled };
          await invoke('set_app_preferences', { preferences: reconciled });
          if (!cancelled) setAppPreferences(reconciled);
        }
      } catch (error) {
        console.error('Failed to load app preferences:', error);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [autostart]);

  const changeOffer = useCallback(
    async (checked: boolean) => {
      if (!notificationSettings || !appPreferences) return;
      const previous = appPreferences;
      setAppPreferences({ ...appPreferences, auto_detect_meetings: checked });
      try {
        await Promise.all([
          updateNotificationSettings({
            ...notificationSettings,
            notification_preferences: { ...notificationSettings.notification_preferences, show_meeting_reminders: checked },
          }),
          invoke('set_auto_detect_meetings', { enabled: checked }),
        ]);
        Analytics.trackSettingsChanged('meeting_reminders', checked.toString()).catch(() => {});
      } catch (error) {
        setAppPreferences(previous);
        failed('the offer to record', error);
      }
    },
    [notificationSettings, appPreferences, updateNotificationSettings],
  );

  const changeOutcomeReady = useCallback(
    async (checked: boolean) => {
      if (!notificationSettings) return;
      try {
        await updateNotificationSettings({
          ...notificationSettings,
          notification_preferences: { ...notificationSettings.notification_preferences, show_transcription_complete: checked },
        });
        Analytics.trackSettingsChanged('outcome_ready_notification', checked.toString()).catch(() => {});
      } catch (error) {
        failed('the outcome notification', error);
      }
    },
    [notificationSettings, updateNotificationSettings],
  );

  const changeLaunchAtStartup = async (checked: boolean) => {
    const previous = launchAtStartup;
    setLaunchAtStartup(checked);
    try {
      if (checked) await enableAutostart();
      else await disableAutostart();
      if (appPreferences) {
        const next = { ...appPreferences, launch_at_startup: checked };
        setAppPreferences(next);
        await invoke('set_app_preferences', { preferences: next });
      }
      Analytics.trackSettingsChanged('launch_at_startup', checked.toString()).catch(() => {});
    } catch (error) {
      setLaunchAtStartup(previous);
      failed('opening at login', error);
    }
  };

  const changeShowInDock = async (checked: boolean) => {
    if (!appPreferences) return;
    const previous = appPreferences;
    setAppPreferences({ ...appPreferences, show_in_dock: checked });
    try {
      await invoke('set_show_in_dock', { show: checked });
      Analytics.trackSettingsChanged('show_in_dock', checked.toString()).catch(() => {});
    } catch (error) {
      setAppPreferences(previous);
      failed('the Dock setting', error);
    }
  };

  const mac = platform === 'macos';
  return (
    <>
      <SettingsCard title="Notifications">
        <SwitchRow
          title="Offer to record when a meeting starts"
          description={`Zoom, Meet, Teams or a calendar event. Detection stays on this ${deviceName}.`}
          checked={
            (notificationSettings?.notification_preferences.show_meeting_reminders ?? false) ||
            (appPreferences?.auto_detect_meetings ?? false)
          }
          onCheckedChange={changeOffer}
          disabled={!notificationSettings || !appPreferences}
        />
        <SwitchRow
          title="Tell me when an outcome is ready"
          description="Includes whether it was sent anywhere."
          checked={notificationSettings?.notification_preferences.show_transcription_complete ?? false}
          onCheckedChange={changeOutcomeReady}
          disabled={!notificationSettings}
        />
      </SettingsCard>

      {autostart && (
        <SettingsCard title="Start faster">
          <SwitchRow
            title="Open at login"
            checked={launchAtStartup ?? false}
            onCheckedChange={changeLaunchAtStartup}
            disabled={launchAtStartup === null}
          />
        </SettingsCard>
      )}

      {settingsFeature('menuBar', device) && (
        <SettingsCard title={`On this ${deviceName}`}>
          <SwitchRow
            title={mac ? 'Show in Dock' : 'Show in taskbar'}
            description={mac ? 'Show the Skjald icon in the Dock and app switcher.' : 'Show the Skjald icon in the taskbar.'}
            checked={appPreferences?.show_in_dock ?? true}
            onCheckedChange={changeShowInDock}
            disabled={!appPreferences}
          />
        </SettingsCard>
      )}
    </>
  );
}
