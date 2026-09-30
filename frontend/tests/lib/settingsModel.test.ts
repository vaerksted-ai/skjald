import { describe, expect, test } from 'bun:test';

import {
  DEFAULT_SETTINGS_KEY,
  ENABLE_PRIVACY_TOOLS,
  ENABLE_SKJALD_CLOUD,
  SETTINGS_FLAGS,
  SETTINGS_ROUTE_PAGES,
  isSettingsKey,
  isSettingsPageAvailable,
  isSettingsShellPath,
  meterIsNearLimit,
  resolveSettingsKey,
  settingsCrumb,
  settingsFeature,
  settingsGroupOf,
  settingsGroups,
  settingsLabel,
  settingsParentOf,
  type SettingsGroupKey,
  type SettingsKey,
} from '../../src/components/settings/model';

const ON = { privacyTools: true, skjaldCloud: false };
const OFF = { privacyTools: false, skjaldCloud: false };

describe('settingsGroups', () => {
  test('lists the six groups in the design order with the prototype copy', () => {
    expect(settingsGroups('ipad')).toEqual([
      { key: 'plan', label: 'Plan', description: 'Free · on this iPad' },
      { key: 'general', label: 'General', description: 'Notifications, shortcuts' },
      { key: 'recording', label: 'Recording', description: 'Microphone, dictation' },
      { key: 'transcription', label: 'Transcription', description: 'Language, outcome, words' },
      { key: 'connections', label: 'Connections', description: 'Calendar, apps, webhooks' },
      { key: 'privacy', label: 'Privacy & data', description: 'Keep & delete, requests' },
    ]);
  });

  test('the Plan description names this device', () => {
    const plan = (device: Parameters<typeof settingsGroups>[0]) => settingsGroups(device)[0].description;
    expect(plan('iphone')).toBe('Free · on this iPhone');
    expect(plan('ipad')).toBe('Free · on this iPad');
    expect(plan('mac')).toBe('Free · on this Mac');
    expect(plan('other')).toBe('Free · on this computer');
  });

  test('no other description depends on the device', () => {
    expect(settingsGroups('mac').slice(1)).toEqual(settingsGroups('iphone').slice(1));
  });
});

describe('sub-pages', () => {
  test('a sub-page belongs to its parent group', () => {
    const parents: Record<string, SettingsGroupKey> = {
      vocabulary: 'transcription',
      models: 'transcription',
      webhooks: 'connections',
      developer: 'connections',
      erase: 'privacy',
      record: 'privacy',
    };
    for (const [sub, parent] of Object.entries(parents)) {
      expect(settingsParentOf(sub as SettingsKey)).toBe(parent);
      expect(settingsGroupOf(sub as SettingsKey)).toBe(parent);
    }
  });

  test('a group has no parent and is its own group', () => {
    expect(settingsParentOf('privacy')).toBeNull();
    expect(settingsGroupOf('privacy')).toBe('privacy');
  });

  test('labels and crumbs follow the prototype', () => {
    expect(settingsLabel('webhooks')).toBe('Webhooks and local API');
    expect(settingsLabel('erase')).toBe('Someone asked to be removed');
    expect(settingsLabel('record')).toBe('Processing record');
    expect(settingsCrumb('privacy')).toBe('Privacy & data');
    expect(settingsCrumb('vocabulary')).toBe('Transcription › Vocabulary');
  });
});

describe('the Privacy tools flag', () => {
  test('is on: the erasure request and the processing record exist', () => {
    expect(ENABLE_PRIVACY_TOOLS).toBe(true);
  });

  test('gates only erase and record', () => {
    expect(isSettingsPageAvailable('erase', OFF)).toBe(false);
    expect(isSettingsPageAvailable('record', OFF)).toBe(false);
    expect(isSettingsPageAvailable('erase', ON)).toBe(true);
    expect(isSettingsPageAvailable('record', ON)).toBe(true);
    expect(isSettingsPageAvailable('privacy', OFF)).toBe(true);
    expect(isSettingsPageAvailable('webhooks', OFF)).toBe(true);
  });

  test('an unavailable page resolves to the default', () => {
    expect(resolveSettingsKey('erase', OFF)).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('erase', ON)).toBe('erase');
  });
});

describe('Skjald Cloud flag', () => {
  test('is off by default: there is no Skjald Cloud service', () => {
    expect(ENABLE_SKJALD_CLOUD).toBe(false);
    expect(SETTINGS_FLAGS.skjaldCloud).toBe(false);
  });
});

describe('resolveSettingsKey', () => {
  test('keeps a known key and falls back for anything else', () => {
    expect(resolveSettingsKey('models')).toBe('models');
    expect(resolveSettingsKey('retention')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey('')).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey(null)).toBe(DEFAULT_SETTINGS_KEY);
    expect(resolveSettingsKey(undefined)).toBe(DEFAULT_SETTINGS_KEY);
  });

  test('isSettingsKey knows groups and sub-pages only', () => {
    expect(isSettingsKey('plan')).toBe(true);
    expect(isSettingsKey('vocabulary')).toBe(true);
    expect(isSettingsKey('advanced')).toBe(false);
    expect(isSettingsKey('toString')).toBe(false);
  });
});

describe('settingsFeature (platform filtering)', () => {
  test('dictation, hotkeys, the menu bar and autostart are desktop only', () => {
    for (const feature of ['dictation', 'globalHotkey', 'menuBar', 'autostart'] as const) {
      expect(settingsFeature(feature, 'mac')).toBe(true);
      expect(settingsFeature(feature, 'other')).toBe(true);
      expect(settingsFeature(feature, 'ipad')).toBe(false);
      expect(settingsFeature(feature, 'iphone')).toBe(false);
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
  test('every pre-v4 route maps to an existing page', () => {
    for (const key of Object.values(SETTINGS_ROUTE_PAGES)) expect(isSettingsKey(key)).toBe(true);
    expect(SETTINGS_ROUTE_PAGES['/settings/language']).toBe('transcription');
    expect(SETTINGS_ROUTE_PAGES['/settings/destinations']).toBe('webhooks');
    expect(SETTINGS_ROUTE_PAGES['/settings/retention']).toBe('privacy');
  });

  test('the shell draws /settings and the mapped routes, not the new-webhook form', () => {
    expect(isSettingsShellPath('/settings')).toBe(true);
    expect(isSettingsShellPath('/settings/')).toBe(true);
    expect(isSettingsShellPath('/settings/models')).toBe(true);
    expect(isSettingsShellPath('/settings/destinations/new')).toBe(false);
    expect(isSettingsShellPath('/speakers')).toBe(false);
    expect(isSettingsShellPath('/')).toBe(false);
  });
});
