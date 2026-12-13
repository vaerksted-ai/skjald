import { describe, expect, test } from 'bun:test';

import {
  DEFAULT_SETTINGS_KEY,
  ENABLE_OWN_SERVER,
  ENABLE_PRIVACY_TOOLS,
  ENABLE_SKJALD_CLOUD,
  SETTINGS_FLAGS,
  SETTINGS_ROUTE_PAGES,
  calendarValue,
  cloudValue,
  destinationsValue,
  isSettingsKey,
  isSettingsPageAvailable,
  isSettingsShellPath,
  languageValue,
  meterIsNearLimit,
  privacyValue,
  resolveSettingsKey,
  settingsCrumb,
  settingsFeature,
  settingsGroupOf,
  settingsLabel,
  settingsParentOf,
  settingsRows,
  settingsSections,
  settingsTitle,
  type SettingsFlags,
  type SettingsKey,
} from '../../src/components/settings/model';

const ON: SettingsFlags = { privacyTools: true, skjaldCloud: true };
const NO_CLOUD: SettingsFlags = { privacyTools: true, skjaldCloud: false };
const NO_TOOLS: SettingsFlags = { privacyTools: false, skjaldCloud: false };

describe('settingsRows', () => {
  test('are the rows in their groups (the native app\'s grouping), Skjald Cloud only behind its flag', () => {
    expect(settingsRows('iphone', ON)).toEqual([
      { key: 'account', label: 'Account', section: 'Account' },
      { key: 'cloud', label: 'Process meetings', section: 'Processing' },
      { key: 'models', label: 'Models', section: 'Processing' },
      { key: 'general', label: 'Recording', section: 'Meetings' },
      { key: 'calendar', label: 'Calendar & reminders', section: 'Meetings' },
      { key: 'permissions', label: 'Permissions', section: 'Meetings' },
      { key: 'destinations', label: 'Send to', section: 'Meetings' },
      { key: 'privacy', label: 'Privacy', section: 'Privacy & data' },
      { key: 'appearance', label: 'Appearance', section: 'App' },
      { key: 'about', label: 'About', section: 'App' },
    ]);
  });

  test('with Skjald Cloud off the Account and Process meetings rows are not in the list', () => {
    expect(settingsRows('iphone', NO_CLOUD).map((r) => r.key)).toEqual([
      'models',
      'general',
      'calendar',
      'permissions',
      'destinations',
      'privacy',
      'appearance',
      'about',
    ]);
  });

  test('sections group rows under the mono headings in order', () => {
    expect(settingsSections('mac', ON).map((g) => [g.section, g.rows.map((r) => r.key)])).toEqual([
      ['Processing', ['cloud']],
      ['Meetings', ['general', 'calendar', 'permissions', 'destinations']],
      ['Privacy & data', ['privacy']],
      ['App', ['appearance', 'about']],
      ['Devices', ['developer']],
    ]);
  });

  test('the Account row is hidden on Mac only; Process meetings stays, so Device processing keeps its page', () => {
    expect(settingsRows('mac', ON).map((r) => r.key)).not.toContain('account');
    expect(settingsRows('mac', ON).map((r) => r.key)).toContain('cloud');
    for (const device of ['iphone', 'ipad', 'other'] as const) {
      expect(settingsRows(device, ON).map((r) => r.key)).toContain('account');
    }
    expect(isSettingsPageAvailable('account', ON, 'mac')).toBe(false);
    expect(resolveSettingsKey('account', ON, 'mac')).toBe(DEFAULT_SETTINGS_KEY);
    expect(isSettingsPageAvailable('account', ON, 'iphone')).toBe(true);
  });

  test('desktop adds Developer under Devices; iPhone and iPad never have it', () => {
    expect(settingsRows('other', NO_CLOUD).map((r) => r.key)).toContain('developer');
    for (const device of ['iphone', 'ipad'] as const) {
      expect(settingsRows(device, ON).map((r) => r.key)).not.toContain('developer');
    }
  });

  test('iPhone and iPad get Models (the model choice) where desktop has Developer', () => {
    for (const device of ['iphone', 'ipad'] as const) {
      expect(settingsRows(device, ON).map((r) => r.key)).toContain('models');
    }
    for (const device of ['mac', 'other'] as const) {
      expect(settingsRows(device, ON).map((r) => r.key)).not.toContain('models');
    }
  });

  test('Reminders are part of Calendar & reminders, not a row of their own', () => {
    expect(settingsRows('mac', ON).map((r) => r.key)).not.toContain('notifications');
    expect(settingsParentOf('notifications')).toBe('calendar');
    expect(settingsGroupOf('notifications')).toBe('calendar');
    expect(settingsCrumb('notifications')).toBe('Calendar & reminders › Reminders');
  });

  test('none of the old taxonomy is left', () => {
    const keys = settingsRows('mac', ON).map((r) => r.key) as string[];
    for (const gone of ['plan', 'recording', 'transcription', 'connections', 'language', 'processOn']) {
      expect(keys).not.toContain(gone);
    }
  });
});

describe('Apple Watch row', () => {
  test('shows under Devices only while a watch is paired', () => {
    expect(settingsRows('iphone', ON).map((r) => r.key)).not.toContain('watch');
    const paired = settingsRows('iphone', { ...ON, appleWatch: true });
    expect(paired.find((r) => r.key === 'watch')).toEqual({ key: 'watch', label: 'Apple Watch', section: 'Devices' });
  });
});

describe('labels and titles', () => {
  test('General is Recording, and the outcome language opens from it', () => {
    expect(settingsLabel('general')).toBe('Recording');
    expect(settingsCrumb('general')).toBe('Recording');
    expect(settingsParentOf('language')).toBe('general');
    expect(settingsCrumb('language')).toBe('Recording › Language');
  });


  test('sub-pages belong to Privacy and read as the prototype has them', () => {
    for (const sub of ['erase', 'record'] as const) {
      expect(settingsParentOf(sub)).toBe('privacy');
      expect(settingsGroupOf(sub)).toBe('privacy');
    }
    expect(settingsLabel('erase')).toBe('Remove a person');
    expect(settingsLabel('record')).toBe('Processing record');
    expect(settingsCrumb('erase')).toBe('Privacy › Remove a person');
    expect(settingsCrumb('privacy')).toBe('Privacy');
  });

  test('a group has no parent and is its own group', () => {
    expect(settingsParentOf('privacy')).toBeNull();
    expect(settingsGroupOf('privacy')).toBe('privacy');
  });
});

describe('the Privacy tools flag', () => {
  test('is on: the removal request and the processing record exist', () => {
    expect(ENABLE_PRIVACY_TOOLS).toBe(true);
  });

  test('gates only erase and record', () => {
    expect(isSettingsPageAvailable('erase', NO_TOOLS)).toBe(false);
    expect(isSettingsPageAvailable('record', NO_TOOLS)).toBe(false);
    expect(isSettingsPageAvailable('erase', ON)).toBe(true);
    expect(isSettingsPageAvailable('record', ON)).toBe(true);
    expect(isSettingsPageAvailable('privacy', NO_TOOLS)).toBe(true);
    expect(isSettingsPageAvailable('language', NO_TOOLS)).toBe(true);
  });

  test('an unavailable page resolves to the default', () => {
    expect(resolveSettingsKey('erase', NO_TOOLS)).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('erase', ON)).toBe('erase');
  });
});

describe('Your own server flag', () => {
  test('is off until the build that ships it', () => {
    expect(ENABLE_OWN_SERVER).toBe(false);
  });
});

describe('Skjald Cloud flag', () => {
  test('is always on', () => {
    expect(ENABLE_SKJALD_CLOUD).toBe(true);
    expect(SETTINGS_FLAGS.skjaldCloud).toBe(true);
  });

  test('the page does not exist while it is off', () => {
    expect(isSettingsPageAvailable('account', NO_CLOUD)).toBe(false);
    expect(isSettingsPageAvailable('account', ON)).toBe(true);
    expect(resolveSettingsKey('account', NO_CLOUD)).toBe(DEFAULT_SETTINGS_KEY);
    expect(SETTINGS_ROUTE_PAGES['/settings/account']).toBe('account');
    expect(isSettingsPageAvailable('cloud', NO_CLOUD)).toBe(false);
    expect(isSettingsPageAvailable('cloud', ON)).toBe(true);
    expect(resolveSettingsKey('cloud', NO_CLOUD)).toBe(DEFAULT_SETTINGS_KEY);
  });
});

describe('the Developer page', () => {
  test('is desktop only, judged by the device when one is given', () => {
    expect(isSettingsPageAvailable('developer', ON, 'mac')).toBe(true);
    expect(isSettingsPageAvailable('developer', ON, 'other')).toBe(true);
    expect(isSettingsPageAvailable('developer', ON, 'iphone')).toBe(false);
    expect(isSettingsPageAvailable('developer', ON, 'ipad')).toBe(false);
    expect(isSettingsPageAvailable('developer', ON, null)).toBe(true);
  });

  test('a deep link to it on iOS falls back to the default', () => {
    expect(resolveSettingsKey('developer', ON, 'iphone')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('developer', ON, 'mac')).toBe('developer');
  });
});

describe('resolveSettingsKey', () => {
  test('keeps a known key and falls back for anything else', () => {
    expect(resolveSettingsKey('privacy')).toBe('privacy');
    expect(resolveSettingsKey('retention')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('plan')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey(null)).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey(undefined)).toBe(DEFAULT_SETTINGS_KEY);
  });

  test('isSettingsKey knows rows and sub-pages only', () => {
    expect(isSettingsKey('language')).toBe(true);
    expect(isSettingsKey('erase')).toBe(true);
    expect(isSettingsKey('plan')).toBe(false);
    expect(isSettingsKey('vocabulary')).toBe(false);
    expect(isSettingsKey('toString')).toBe(false);
  });
});

describe('row values', () => {
  test('Language is Auto until an outcome language is pinned', () => {
    const label = (code: string) => ({ da: 'Dansk' })[code as 'da'] ?? code;
    expect(languageValue(null, label)).toBe('Auto');
    expect(languageValue('da', label)).toBe('Dansk');
  });

  test('Where outcomes go names what is switched on', () => {
    const d = (name: string, enabled: boolean) => ({ name, enabled });
    expect(destinationsValue([])).toBe('None');
    expect(destinationsValue([d('Notion', false)])).toBe('None');
    expect(destinationsValue([d('Notion', true), d('Mail', false)])).toBe('Notion');
    expect(destinationsValue([d('Notion', true), d('Mail', true)])).toBe('Notion, Mail');
    expect(destinationsValue([d('Notion', true), d('Mail', true), d('Slack', true), d('Pipedrive', true)])).toBe(
      'Notion, Mail +2',
    );
  });

  test('Calendar names the connected calendars, or Off', () => {
    expect(calendarValue([])).toBe('Off');
    expect(calendarValue(['Google'])).toBe('Google');
    expect(calendarValue(['Google', 'Outlook'])).toBe('Google, Outlook');
  });

  test('Privacy says how long recordings stay', () => {
    expect(privacyValue('90d')).toBe('90 days');
    expect(privacyValue('7d')).toBe('7 days');
    expect(privacyValue('keep')).toBe('Keep');
  });

  test('Skjald Cloud is Off until a plan is bought', () => {
    expect(cloudValue(null)).toBe('Off');
    expect(cloudValue({ plan: 'free' })).toBe('Off');
    expect(cloudValue({ plan: 'cloud' })).toBe('On');
  });
});

describe('settingsFeature (platform filtering)', () => {
  test('dictation, hotkeys, the menu bar, autostart and Developer are desktop only', () => {
    for (const feature of ['dictation', 'globalHotkey', 'menuBar', 'autostart', 'developer'] as const) {
      expect(settingsFeature(feature, 'mac')).toBe(true);
      expect(settingsFeature(feature, 'other')).toBe(true);
      expect(settingsFeature(feature, 'ipad')).toBe(false);
      expect(settingsFeature(feature, 'iphone')).toBe(false);
    }
  });

  test('plans, the words meter and the paywall are everywhere except Mac', () => {
    expect(settingsFeature('plans', 'mac')).toBe(false);
    for (const device of ['iphone', 'ipad', 'other'] as const) {
      expect(settingsFeature('plans', device)).toBe(true);
    }
  });

  test('call audio is recorded on desktop and explained on iPhone and iPad', () => {
    expect(settingsFeature('callAudio', 'mac')).toBe(true);
    expect(settingsFeature('callAudio', 'ipad')).toBe(false);
    expect(settingsFeature('callAudioUnavailable', 'ipad')).toBe(true);
    expect(settingsFeature('callAudioUnavailable', 'iphone')).toBe(true);
    expect(settingsFeature('callAudioUnavailable', 'mac')).toBe(false);
  });
});

describe('meterIsNearLimit', () => {
  test('the note changes at 80%', () => {
    expect(meterIsNearLimit(0.79)).toBe(false);
    expect(meterIsNearLimit(0.8)).toBe(true);
    expect(meterIsNearLimit(1)).toBe(true);
  });
});

describe('routes', () => {
  test('every pre-v5 route maps to an existing page', () => {
    for (const key of Object.values(SETTINGS_ROUTE_PAGES)) expect(isSettingsKey(key)).toBe(true);
    expect(SETTINGS_ROUTE_PAGES['/settings/language']).toBe('language');
    expect(SETTINGS_ROUTE_PAGES['/settings/vocabulary']).toBe('language');
    expect(SETTINGS_ROUTE_PAGES['/settings/destinations']).toBe('destinations');
    expect(SETTINGS_ROUTE_PAGES['/settings/retention']).toBe('privacy');
    for (const route of ['recording', 'dictation', 'models', 'developer']) {
      expect(SETTINGS_ROUTE_PAGES[`/settings/${route}`] as SettingsKey).toBe('developer');
    }
  });

  test('the shell draws /settings and the mapped routes, not the new-webhook form', () => {
    expect(isSettingsShellPath('/settings')).toBe(true);
    expect(isSettingsShellPath('/settings/')).toBe(true);
    expect(isSettingsShellPath('/settings/privacy')).toBe(true);
    expect(isSettingsShellPath('/settings/destinations/new')).toBe(false);
    expect(isSettingsShellPath('/speakers')).toBe(false);
    expect(isSettingsShellPath('/')).toBe(false);
  });
});
