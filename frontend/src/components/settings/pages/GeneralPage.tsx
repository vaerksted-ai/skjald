'use client';

import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  disable as disableAutostart,
  enable as enableAutostart,
  isEnabled as isAutostartEnabled,
} from '@tauri-apps/plugin-autostart';
import { toast } from 'sonner';
import { useTheme } from '@/components/ThemeProvider';
import { useConfig } from '@/contexts/ConfigContext';
import { usePlatform } from '@/hooks/usePlatform';
import Analytics from '@/lib/analytics';
import type { ThemePreference } from '@/lib/theme';
import { SegmentedControl, SettingsCard, SettingsNote, SwitchRow, ValueRow } from '../rows';
import { useSettingsSummary } from '../useSettingsSummary';
import { settingsDeviceName, settingsFeature } from '../model';
import { spokenLanguageValue } from '../languages';
import { useSettingsNav } from '../nav';
import { useAnnounce } from '../useAnnounce';
import { scheduleCalendarReminders } from '@/lib/calendarReminders';
import { remindersOffCopy, type NotificationPermission } from '@/lib/notificationPermission';
import { REMINDER_OPTIONS, reminderChoice, withReminderChoice, type ReminderChoice } from '@/lib/notificationPrefs';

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

const APPEARANCE: readonly { value: ThemePreference; label: string }[] = [
  { value: 'system', label: 'System' },
  { value: 'dark', label: 'Dark' },
  { value: 'light', label: 'Light' },
];

/**
 * The Announce switch, the same one the list's row has. Both are `useAnnounce`, so turning it
 * off in one shows in the other.
 */
export function AnnounceRow() {
  const { announce, setAnnounce } = useAnnounce();
  return (
    <SwitchRow
      title="Announce before recording"
      description="Shows the announcement and, in strict jurisdictions, asks each participant to agree."
      checked={announce ?? true}
      onCheckedChange={(next) => void setAnnounce(next)}
      disabled={announce === null}
    />
  );
}

/**
 * Theme. System follows the device; Dark and Light pin it (`useTheme`, saved in the core's
 * `theme` preference).
 */
export function ThemeCard() {
  const { preference, setPreference } = useTheme();
  return (
    <SettingsCard title="Theme">
      <div className="py-[15px]">
        <SegmentedControl label="Theme" options={APPEARANCE} value={preference} onValueChange={setPreference} />
      </div>
    </SettingsCard>
  );
}

/**
 * Settings > Notifications (v5.1). "Meeting reminders" is Off / 5 / 10 / 15 minutes over two
 * signals (calendar-time reminders and, on desktop, in-app detection of Zoom, Meet and Teams
 * windows) that both end in a one-tap Record notification; Off turns both off, a minute
 * count turns both on. The rest are the core's own preferences, which the notification code
 * reads: "Write-up is ready" (`show_transcription_complete`, also the outcome notification),
 * "Import finished", "Recording paused by a call" (iOS interruptions, `show_recording_paused`)
 * and, on desktop, "when the window is closed" (`show_reminders_when_window_closed`).
 */
export function NotificationCards() {
  const { device } = useSettingsNav();
  const { notificationSettings, loadPreferences, updateNotificationSettings } = useConfig();
  const [appPreferences, setAppPreferences] = useState<AppPreferences | null>(null);
  const [permission, setPermission] = useState<NotificationPermission | null>(null);
  const desktop = settingsFeature('menuBar', device);
  const deviceName = settingsDeviceName(device);

  useEffect(() => {
    void loadPreferences();
  }, [loadPreferences]);

  // Read again whenever the person comes back, e.g. from the system's notification settings.
  useEffect(() => {
    const read = () =>
      invoke<NotificationPermission>('notification_permission_state')
        .then(setPermission)
        .catch(() => setPermission(null));
    read();
    window.addEventListener('focus', read);
    return () => window.removeEventListener('focus', read);
  }, []);

  useEffect(() => {
    let cancelled = false;
    invoke<AppPreferences>('get_app_preferences')
      .then((prefs) => !cancelled && setAppPreferences(prefs))
      .catch((error) => console.error('Failed to load app preferences:', error));
    return () => {
      cancelled = true;
    };
  }, []);

  const changeReminder = useCallback(
    async (choice: ReminderChoice) => {
      if (!notificationSettings || !appPreferences) return;
      const previous = appPreferences;
      const on = choice !== 'off';
      // Turning reminders on from Off also turns detection on (as the old switch did);
      // moving between minute counts leaves it as it is.
      const wasOff = reminderChoice(notificationSettings.notification_preferences) === 'off';
      const detect = on && (wasOff || appPreferences.auto_detect_meetings);
      setAppPreferences({ ...appPreferences, auto_detect_meetings: detect });
      try {
        await Promise.all([
          updateNotificationSettings(withReminderChoice(notificationSettings, choice)),
          invoke('set_auto_detect_meetings', { enabled: detect }),
        ]);
        Analytics.trackSettingsChanged('meeting_reminders', choice).catch(() => {});
        // iPhone and iPad: the reminders are local notifications scheduled ahead, so the new
        // lead time (or Off) has to be applied to the ones already pending.
        if (!desktop) void scheduleCalendarReminders().catch(() => {});
      } catch (error) {
        setAppPreferences(previous);
        failed('the reminder', error);
      }
    },
    [notificationSettings, appPreferences, updateNotificationSettings, desktop],
  );

  const changePreference = useCallback(
    async (
      key: 'show_transcription_complete' | 'show_import_finished' | 'show_recording_paused' | 'show_reminders_when_window_closed',
      checked: boolean,
    ) => {
      if (!notificationSettings) return;
      try {
        await updateNotificationSettings({
          ...notificationSettings,
          notification_preferences: { ...notificationSettings.notification_preferences, [key]: checked },
        });
        Analytics.trackSettingsChanged(`notification_${key}`, checked.toString()).catch(() => {});
      } catch (error) {
        failed('the notification', error);
      }
    },
    [notificationSettings, updateNotificationSettings],
  );

  const prefs = notificationSettings?.notification_preferences;
  const off = remindersOffCopy(permission, deviceName);
  return (
    <SettingsCard>
      {off && (
        <div role="status" className="border-b border-rule py-[15px]">
          <div className="text-row-title text-signal">{off.title}</div>
          <div className="mt-[3px] text-[0.8125rem] leading-[1.45] text-ink-muted [text-wrap:pretty]">{off.body}</div>
        </div>
      )}
      <div className="py-[15px]">
        <div className="text-row-title text-fg">Meeting reminders</div>
        <div className="mb-3 mt-[3px] text-[0.8125rem] leading-[1.45] text-ink-muted [text-wrap:pretty]">
          Before a calendar meeting, with a Record button. Detection stays on this {deviceName}.
        </div>
        <SegmentedControl
          label="Meeting reminders"
          options={REMINDER_OPTIONS}
          value={prefs ? reminderChoice(prefs) : undefined}
          onValueChange={changeReminder}
          disabled={!notificationSettings || !appPreferences}
        />
      </div>
      <SwitchRow
        title="Write-up is ready"
        description="With Open and Send buttons."
        checked={prefs?.show_transcription_complete ?? false}
        onCheckedChange={(checked) => void changePreference('show_transcription_complete', checked)}
        disabled={!notificationSettings}
      />
      <SwitchRow
        title="Import finished"
        checked={prefs?.show_import_finished ?? true}
        onCheckedChange={(checked) => void changePreference('show_import_finished', checked)}
        disabled={!notificationSettings}
      />
      {!desktop && (
        <SwitchRow
          title="Recording paused by a call"
          description="So you can resume it."
          checked={prefs?.show_recording_paused ?? true}
          onCheckedChange={(checked) => void changePreference('show_recording_paused', checked)}
          disabled={!notificationSettings}
        />
      )}
      {desktop && (
        <SwitchRow
          title={`On ${deviceName}, when the window is closed`}
          description={device === 'mac' ? 'Reminders come from the menu bar icon.' : 'Reminders come from the tray icon.'}
          checked={prefs?.show_reminders_when_window_closed ?? true}
          onCheckedChange={(checked) => void changePreference('show_reminders_when_window_closed', checked)}
          disabled={!notificationSettings}
        />
      )}
    </SettingsCard>
  );
}

/**
 * Settings > General: Theme, the two language rows (Meeting language and Notes written in, both open the
 * Language page), the Announce switch, and on desktop what starts and shows Skjald.
 *
 * - "Start faster", desktop only: "Open at login" follows the OS's real login-item state.
 * - "On this <device>", desktop only: "Show in Dock" / "Show in taskbar".
 */
export function GeneralPage() {
  const { device, open } = useSettingsNav();
  const summary = useSettingsSummary('general');
  const { selectedLanguage } = useConfig();
  const platform = usePlatform();
  const [appPreferences, setAppPreferences] = useState<AppPreferences | null>(null);
  const [launchAtStartup, setLaunchAtStartup] = useState<boolean | null>(null);
  const autostart = settingsFeature('autostart', device);
  const deviceName = settingsDeviceName(device);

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

  // Mac only: the menu bar icon (the core's `get/set_menu_bar_icon`; it refuses Off while the
  // Dock icon is also off, so the app stays reachable).
  const [menuBarIcon, setMenuBarIcon] = useState<boolean | null>(null);
  useEffect(() => {
    if (!mac) return;
    invoke<boolean>('get_menu_bar_icon')
      .then(setMenuBarIcon)
      .catch((error) => console.error('Failed to load the menu bar icon setting:', error));
  }, [mac]);
  const changeMenuBarIcon = async (checked: boolean) => {
    const previous = menuBarIcon;
    setMenuBarIcon(checked);
    try {
      await invoke('set_menu_bar_icon', { enabled: checked });
      Analytics.trackSettingsChanged('menu_bar_icon', checked.toString()).catch(() => {});
    } catch (error) {
      setMenuBarIcon(previous);
      failed('the menu bar icon', error);
    }
  };
  return (
    <>
      <ThemeCard />

      <SettingsCard>
        <ValueRow title="Meeting language" value={spokenLanguageValue(selectedLanguage)} onPress={() => open('language')} />
        <ValueRow title="Notes written in" value={summary.language} onPress={() => open('language')} />
        <AnnounceRow />
      </SettingsCard>
      <SettingsNote className="-mt-3 mb-6">Off, Record starts at once and no announcement is shown.</SettingsNote>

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
          {mac && (
            <SwitchRow
              title="Menu bar icon"
              description="The ring in the menu bar. While recording it shows a dot, and a click stops the recording."
              checked={menuBarIcon ?? true}
              onCheckedChange={changeMenuBarIcon}
              disabled={menuBarIcon === null}
            />
          )}
        </SettingsCard>
      )}
    </>
  );
}
