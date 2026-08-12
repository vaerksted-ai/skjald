"use client"

import { useEffect, useState, useRef } from "react"
import { Switch } from "./ui/switch"
import { invoke } from "@tauri-apps/api/core"
import { enable as enableAutostart, disable as disableAutostart, isEnabled as isAutostartEnabled } from "@tauri-apps/plugin-autostart"
import Analytics from "@/lib/analytics"
import AnalyticsConsentSwitch from "./AnalyticsConsentSwitch"
import { useConfig } from "@/contexts/ConfigContext"
import { usePlatform } from "@/hooks/usePlatform"
import { SettingsGroup, SettingsRow } from "./settings/SettingsGroup"

interface AppPreferences {
  launch_at_startup: boolean
  always_show_hud: boolean
  show_in_dock: boolean
  auto_add_to_dictionary: boolean
  auto_detect_meetings: boolean
}

export function PreferenceSettings() {
  const {
    notificationSettings,
    storageLocations,
    isLoadingPreferences,
    loadPreferences,
    updateNotificationSettings,
    isAutoSummary,
    toggleIsAutoSummary,
  } = useConfig();

  const hasTrackedViewRef = useRef(false);

  const platform = usePlatform();
  const isMacOS = platform === 'macos';
  const [appPreferences, setAppPreferences] = useState<AppPreferences | null>(null);
  const [launchAtStartup, setLaunchAtStartup] = useState<boolean | null>(null);

  // Lazy load preferences on mount (only loads if not already cached)
  useEffect(() => {
    loadPreferences();
    // Reset tracking ref on mount (every tab visit)
    hasTrackedViewRef.current = false;
  }, [loadPreferences]);

  // Track preferences viewed analytics on every tab visit (once per mount)
  useEffect(() => {
    if (hasTrackedViewRef.current) return;
    // Wait for preferences to be available (either from cache or after loading)
    if (notificationSettings || !isLoadingPreferences) {
      Analytics.track('preferences_viewed', {});
      hasTrackedViewRef.current = true;
    }
  }, [notificationSettings, isLoadingPreferences]);

  // Load app preferences, and sync the "launch at startup" toggle with the real OS state
  // (rather than just trusting the stored preference) since the user could have changed it
  // outside the app, e.g. via OS-level startup/login item settings.
  useEffect(() => {
    let cancelled = false;

    (async () => {
      try {
        const [prefs, autostartEnabled] = await Promise.all([
          invoke<AppPreferences>('get_app_preferences'),
          isAutostartEnabled(),
        ]);
        if (cancelled) return;

        setAppPreferences(prefs);
        setLaunchAtStartup(autostartEnabled);

        if (prefs.launch_at_startup !== autostartEnabled) {
          const reconciled = { ...prefs, launch_at_startup: autostartEnabled };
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
  }, []);

  const handleLaunchAtStartupChange = async (checked: boolean) => {
    const previous = launchAtStartup;
    setLaunchAtStartup(checked);
    try {
      if (checked) {
        await enableAutostart();
      } else {
        await disableAutostart();
      }
      if (appPreferences) {
        const next = { ...appPreferences, launch_at_startup: checked };
        setAppPreferences(next);
        await invoke('set_app_preferences', { preferences: next });
      }
      await Analytics.trackSettingsChanged('launch_at_startup', checked.toString());
    } catch (error) {
      console.error('Failed to update launch at startup setting:', error);
      setLaunchAtStartup(previous);
    }
  };

  const handleShowInDockChange = async (checked: boolean) => {
    if (!appPreferences) return;
    const previous = appPreferences;
    setAppPreferences({ ...appPreferences, show_in_dock: checked });
    try {
      await invoke('set_show_in_dock', { show: checked });
      await Analytics.trackSettingsChanged('show_in_dock', checked.toString());
    } catch (error) {
      console.error('Failed to update show in dock setting:', error);
      setAppPreferences(previous);
    }
  };

  // "Meeting reminders" is a single user-facing toggle over two independent backend
  // signals (calendar-time polling and in-app window detection) that both resolve to
  // the same thing from the user's perspective: a one-click Record notification when
  // a meeting starts. Flipping it sets both flags together.
  const handleMeetingRemindersChange = async (checked: boolean) => {
    if (!notificationSettings || !appPreferences) return;
    const previousAppPreferences = appPreferences;
    setAppPreferences({ ...appPreferences, auto_detect_meetings: checked });
    try {
      await Promise.all([
        updateNotificationSettings({
          ...notificationSettings,
          notification_preferences: {
            ...notificationSettings.notification_preferences,
            show_meeting_reminders: checked,
          },
        }),
        invoke('set_auto_detect_meetings', { enabled: checked }),
      ]);
      await Analytics.trackSettingsChanged('meeting_reminders', checked.toString());
    } catch (error) {
      console.error('Failed to update meeting reminders setting:', error);
      setAppPreferences(previousAppPreferences);
    }
  };

  // Show loading only if we're actually loading and don't have cached data
  if (isLoadingPreferences && !notificationSettings && !storageLocations) {
    return <div className="max-w-2xl mx-auto p-6">Loading Preferences...</div>
  }

  return (
    <div className="space-y-8">
      <SettingsGroup title="Notifications">
        <SettingsRow
          title="Meeting reminders"
          description="Get a notification with a one-click Record button when a meeting starts, whether that's on your connected calendar or when you join Zoom, Google Meet, or Microsoft Teams"
          control={
            <Switch
              checked={(notificationSettings?.notification_preferences.show_meeting_reminders ?? false) || (appPreferences?.auto_detect_meetings ?? false)}
              onCheckedChange={handleMeetingRemindersChange}
              disabled={!notificationSettings || !appPreferences}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Summary">
        <SettingsRow
          title="Auto-generate summary"
          description="Automatically generate a summary when a meeting recording stops"
          control={<Switch checked={isAutoSummary} onCheckedChange={toggleIsAutoSummary} />}
        />
      </SettingsGroup>

      <SettingsGroup title="System">
        <SettingsRow
          title="Launch Skjald at startup"
          description="Automatically start Skjald when you log in"
          control={
            <Switch
              checked={launchAtStartup ?? false}
              onCheckedChange={handleLaunchAtStartupChange}
              disabled={launchAtStartup === null}
            />
          }
        />
        <SettingsRow
          title={isMacOS ? 'Show in Dock' : 'Show in Taskbar'}
          description={
            isMacOS
              ? 'Show the Skjald icon in the Dock and app switcher'
              : 'Show the Skjald icon in the taskbar'
          }
          control={
            <Switch
              checked={appPreferences?.show_in_dock ?? true}
              onCheckedChange={handleShowInDockChange}
              disabled={!appPreferences}
            />
          }
        />
      </SettingsGroup>

      <AnalyticsConsentSwitch />
    </div>
  )
}
