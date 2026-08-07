export interface SettingsNavRow {
  key: string;
  label: string;
  meta: string;
  path: string;
}

export interface SettingsNavSection {
  title: string;
  rows: SettingsNavRow[];
}

/**
 * Shared taxonomy for the Settings screen, used by both the iPhone push-nav list
 * (IosSettingsScreen) and the desktop master-detail list - keeping the two in lockstep
 * is the point, since desktop is deliberately mirroring the iOS grouped-list design.
 */
export const SETTINGS_SECTIONS: SettingsNavSection[] = [
  {
    title: 'Preferences',
    rows: [
      { key: 'general', label: 'General', meta: 'Startup, notifications, storage', path: '/settings/general' },
      { key: 'recording', label: 'Recording', meta: 'Audio devices & quality', path: '/settings/recording' },
    ],
  },
  {
    title: 'AI models',
    rows: [
      { key: 'transcription', label: 'Transcription', meta: 'Speech-to-text engine & language', path: '/settings/transcription' },
      { key: 'summary', label: 'Summary', meta: 'Model used for meeting summaries', path: '/settings/summary' },
      { key: 'dictation', label: 'Dictation', meta: 'Voice-to-text keyboard shortcut', path: '/settings/dictation' },
    ],
  },
  {
    title: 'Integrations',
    rows: [
      { key: 'calendar', label: 'Calendar', meta: 'Google & Outlook', path: '/settings/calendar' },
      { key: 'developer', label: 'Developer', meta: 'Webhooks & local API', path: '/settings/developer' },
    ],
  },
  {
    title: 'Other',
    rows: [{ key: 'beta', label: 'Beta features', meta: 'Experimental, opt-in', path: '/settings/beta' }],
  },
];
