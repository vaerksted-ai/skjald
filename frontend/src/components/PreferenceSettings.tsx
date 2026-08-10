"use client"

import { useEffect, useState, useRef } from "react"
import { Switch } from "./ui/switch"
import { FolderOpen } from "lucide-react"
import { invoke } from "@tauri-apps/api/core"
import { enable as enableAutostart, disable as disableAutostart, isEnabled as isAutostartEnabled } from "@tauri-apps/plugin-autostart"
import Analytics from "@/lib/analytics"
import AnalyticsConsentSwitch from "./AnalyticsConsentSwitch"
import { useConfig, NotificationSettings } from "@/contexts/ConfigContext"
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

  const [notificationsEnabled, setNotificationsEnabled] = useState<boolean | null>(null);
  const [isInitialLoad, setIsInitialLoad] = useState(true);
  const [previousNotificationsEnabled, setPreviousNotificationsEnabled] = useState<boolean | null>(null);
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

    const trackPreferencesViewed = async () => {
      // Wait for notification settings to be available (either from cache or after loading)
      if (notificationSettings) {
        await Analytics.track('preferences_viewed', {
          notifications_enabled: notificationSettings.notification_preferences.show_recording_started ? 'true' : 'false'
        });
        hasTrackedViewRef.current = true;
      } else if (!isLoadingPreferences) {
        // If not loading and no settings available, track with default value
        await Analytics.track('preferences_viewed', {
          notifications_enabled: 'false'
        });
        hasTrackedViewRef.current = true;
      }
    };

    trackPreferencesViewed();
  }, [notificationSettings, isLoadingPreferences]);

  // Update notificationsEnabled when notificationSettings are loaded from global state
  useEffect(() => {
    if (notificationSettings) {
      // Notification enabled means both started and stopped notifications are enabled
      const enabled =
        notificationSettings.notification_preferences.show_recording_started &&
        notificationSettings.notification_preferences.show_recording_stopped;
      setNotificationsEnabled(enabled);
      if (isInitialLoad) {
        setPreviousNotificationsEnabled(enabled);
        setIsInitialLoad(false);
      }
    } else if (!isLoadingPreferences) {
      // If not loading and no settings, use default
      setNotificationsEnabled(true);
      if (isInitialLoad) {
        setPreviousNotificationsEnabled(true);
        setIsInitialLoad(false);
      }
    }
  }, [notificationSettings, isLoadingPreferences, isInitialLoad])

  useEffect(() => {
    // Skip update on initial load or if value hasn't actually changed
    if (isInitialLoad || notificationsEnabled === null || notificationsEnabled === previousNotificationsEnabled) return;
    if (!notificationSettings) return;

    const handleUpdateNotificationSettings = async () => {
      console.log("Updating notification settings to:", notificationsEnabled);

      try {
        // Update the notification preferences
        const updatedSettings: NotificationSettings = {
          ...notificationSettings,
          notification_preferences: {
            ...notificationSettings.notification_preferences,
            show_recording_started: notificationsEnabled,
            show_recording_stopped: notificationsEnabled,
          }
        };

        console.log("Calling updateNotificationSettings with:", updatedSettings);
        await updateNotificationSettings(updatedSettings);
        setPreviousNotificationsEnabled(notificationsEnabled);
        console.log("Successfully updated notification settings to:", notificationsEnabled);

        // Track notification preference change - only fires when user manually toggles
        await Analytics.track('notification_settings_changed', {
          notifications_enabled: notificationsEnabled.toString()
        });
      } catch (error) {
        console.error('Failed to update notification settings:', error);
      }
    };

    handleUpdateNotificationSettings();
  }, [notificationsEnabled, notificationSettings, isInitialLoad, previousNotificationsEnabled, updateNotificationSettings])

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

  const handleMeetingRemindersChange = async (checked: boolean) => {
    if (!notificationSettings) return;
    try {
      await updateNotificationSettings({
        ...notificationSettings,
        notification_preferences: {
          ...notificationSettings.notification_preferences,
          show_meeting_reminders: checked,
        },
      });
      await Analytics.trackSettingsChanged('show_meeting_reminders', checked.toString());
    } catch (error) {
      console.error('Failed to update meeting reminders setting:', error);
    }
  };

  const handleAutoDetectMeetingsChange = async (checked: boolean) => {
    if (!appPreferences) return;
    const previous = appPreferences;
    setAppPreferences({ ...appPreferences, auto_detect_meetings: checked });
    try {
      await invoke('set_auto_detect_meetings', { enabled: checked });
      await Analytics.trackSettingsChanged('auto_detect_meetings', checked.toString());
    } catch (error) {
      console.error('Failed to update auto-detect meetings setting:', error);
      setAppPreferences(previous);
    }
  };

  const handleOpenFolder = async (folderType: 'database' | 'models' | 'recordings') => {
    try {
      switch (folderType) {
        case 'database':
          await invoke('open_database_folder');
          break;
        case 'models':
          await invoke('open_models_folder');
          break;
        case 'recordings':
          await invoke('open_recordings_folder');
          break;
      }

      // Track storage folder access
      await Analytics.track('storage_folder_opened', {
        folder_type: folderType
      });
    } catch (error) {
      console.error(`Failed to open ${folderType} folder:`, error);
    }
  };

  // Show loading only if we're actually loading and don't have cached data
  if (isLoadingPreferences && !notificationSettings && !storageLocations) {
    return <div className="max-w-2xl mx-auto p-6">Loading Preferences...</div>
  }

  // Show loading if notificationsEnabled hasn't been determined yet
  if (notificationsEnabled === null && !isLoadingPreferences) {
    return <div className="max-w-2xl mx-auto p-6">Loading Preferences...</div>
  }

  // Ensure we have a boolean value for the Switch component
  const notificationsEnabledValue = notificationsEnabled ?? false;

  return (
    <div className="space-y-8">
      <SettingsGroup title="Notifications">
        <SettingsRow
          title="Meeting notifications"
          description="Notify when a meeting starts and stops recording"
          control={<Switch checked={notificationsEnabledValue} onCheckedChange={setNotificationsEnabled} />}
        />
        <SettingsRow
          title="Calendar meeting reminders"
          description="Get a notification with a one-click Record button before meetings on your connected Google or Microsoft calendar"
          control={
            <Switch
              checked={notificationSettings?.notification_preferences.show_meeting_reminders ?? false}
              onCheckedChange={handleMeetingRemindersChange}
              disabled={!notificationSettings}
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
        <SettingsRow
          title="Auto-detect meetings"
          description="Get a notification with a one-click Record button when you join Zoom, Google Meet, or Microsoft Teams"
          control={
            <Switch
              checked={appPreferences?.auto_detect_meetings ?? false}
              onCheckedChange={handleAutoDetectMeetingsChange}
              disabled={!appPreferences}
            />
          }
        />
      </SettingsGroup>

      <div className="space-y-3">
        <SettingsGroup title="Data storage" description="View and access where Skjald stores your data">
          <SettingsRow title="Meeting recordings" align="start">
            <div className="text-xs text-muted-foreground font-mono break-all mb-3">
              {storageLocations?.recordings || 'Loading...'}
            </div>
            <button
              onClick={() => handleOpenFolder('recordings')}
              className="flex items-center gap-2 px-3 py-1.5 text-sm border border-border rounded-md hover:bg-muted transition-colors bg-background"
            >
              <FolderOpen className="w-4 h-4" />
              Open Folder
            </button>
          </SettingsRow>
        </SettingsGroup>
        <p className="text-xs text-muted-foreground">
          Database and models are stored together in your application data directory for unified management.
        </p>
      </div>

      <AnalyticsConsentSwitch />
    </div>
  )
}
