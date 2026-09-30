import { describe, expect, test } from 'bun:test';

import {
  callAudioRowState,
  languageName,
  openFolderLabel,
  WHERE_YOU_RECORD_OPTIONS,
  whereYouRecordDescription,
} from '../../src/lib/recordingSettings';
import {
  acceleratorFromKeyEvent,
  acceleratorLabel,
  holdShortcutLabel,
  shortcutLabel,
} from '../../src/lib/dictationShortcut';
import {
  deviceMetadata,
  deviceName,
  devicesFor,
  deviceValue,
  selectedDeviceLabel,
  withoutMissingDevices,
  type AudioDevice,
} from '../../src/lib/audioDevices';

describe('Where you record', () => {
  test('offers Danmark, Deutschland and France, in that order', () => {
    expect(WHERE_YOU_RECORD_OPTIONS).toEqual([
      { value: 'DK', label: 'Danmark' },
      { value: 'DE', label: 'Deutschland' },
      { value: 'FR', label: 'France' },
    ]);
  });

  test('the description follows the choice, in the design copy', () => {
    expect(whereYouRecordDescription({ strict: false, language: 'da' })).toBe(
      'Telling people is enough. The announcement is in Danish.',
    );
    expect(whereYouRecordDescription({ strict: true, language: 'de' })).toBe(
      'Everyone must agree before anything is kept. The announcement is in German.',
    );
    expect(whereYouRecordDescription({ strict: false, language: 'fr' })).toBe(
      'Telling people is enough. The announcement is in French.',
    );
  });

  test('strictness comes from the core, not from the country', () => {
    expect(whereYouRecordDescription({ strict: true, language: 'fr' })).toContain('Everyone must agree');
    expect(whereYouRecordDescription({ strict: false, language: 'en' })).toContain('in English');
  });

  test('a language code that is not one is shown as it is', () => {
    expect(languageName('da')).toBe('Danish');
    expect(languageName('not a code')).toBe('not a code');
  });
});

describe('Call audio row', () => {
  test('waits until the permission is known', () => {
    expect(callAudioRowState(null)).toBe('loading');
  });

  test('says Recorded only for granted', () => {
    expect(callAudioRowState({ supported: true, status: 'granted' })).toBe('recorded');
    expect(callAudioRowState({ supported: true, status: 'notRequested' })).toBe('allow');
    expect(callAudioRowState({ supported: true, status: 'denied' })).toBe('open-settings');
  });

  test('is hidden where the platform has no such permission', () => {
    expect(callAudioRowState({ supported: false, status: 'unsupported' })).toBe('hidden');
    // Whatever the status, an unsupported platform is never "Recorded".
    expect(callAudioRowState({ supported: false, status: 'granted' })).toBe('hidden');
    expect(callAudioRowState({ supported: true, status: 'unsupported' })).toBe('hidden');
  });
});

describe('file location', () => {
  test('names the file manager, and offers nothing on iPhone and iPad', () => {
    expect(openFolderLabel('mac', 'macos')).toBe('Show in Finder');
    expect(openFolderLabel('other', 'windows')).toBe('Show in Explorer');
    expect(openFolderLabel('other', 'linux')).toBe('Open folder');
    expect(openFolderLabel('iphone', 'macos')).toBeNull();
    expect(openFolderLabel('ipad', 'macos')).toBeNull();
  });
});

describe('dictation shortcuts', () => {
  test('are written with symbols on a Mac and names elsewhere', () => {
    expect(shortcutLabel(['Space', 'Alt'], 'macos')).toBe('⌥ Space');
    expect(shortcutLabel(['Space', 'Super', 'Control'], 'windows')).toBe('Ctrl + Win + Space');
    expect(shortcutLabel(['Fn'], 'macos')).toBe('Fn');
    expect(shortcutLabel([], 'macos')).toBe('—');
  });

  test('the hold shortcut says Hold', () => {
    expect(holdShortcutLabel(['Alt', 'Space'], 'macos')).toBe('Hold ⌥ Space');
    expect(holdShortcutLabel([], 'macos')).toBe('—');
  });

  test('the fallback accelerator reads like the others', () => {
    expect(acceleratorLabel('Alt+Space', 'macos')).toBe('⌥ Space');
    expect(acceleratorLabel('Control+Shift+D', 'linux')).toBe('Ctrl + Shift + D');
  });

  test('a key press is an accelerator only with a modifier and a real key', () => {
    const press = (code: string, mods: Partial<Record<'ctrlKey' | 'altKey' | 'shiftKey' | 'metaKey', boolean>>) => ({
      code,
      ctrlKey: false,
      altKey: false,
      shiftKey: false,
      metaKey: false,
      ...mods,
    });
    expect(acceleratorFromKeyEvent(press('Space', { altKey: true }))).toBe('Alt+Space');
    expect(acceleratorFromKeyEvent(press('KeyD', { ctrlKey: true, shiftKey: true }))).toBe('Control+Shift+D');
    expect(acceleratorFromKeyEvent(press('F5', { metaKey: true }))).toBe('Super+F5');
    expect(acceleratorFromKeyEvent(press('KeyD', {}))).toBeNull();
    expect(acceleratorFromKeyEvent(press('ShiftLeft', { shiftKey: true }))).toBeNull();
  });
});

describe('audio devices', () => {
  const airpods: AudioDevice = { name: 'AirPods', device_type: 'Input' };
  const builtIn: AudioDevice = { name: 'MacBook Pro Microphone', device_type: 'Input' };
  const speakers: AudioDevice = { name: 'Studio Display', device_type: 'Output' };
  const all = [airpods, builtIn, speakers];

  test('a stored choice carries its direction', () => {
    expect(deviceValue(airpods)).toBe('AirPods (input)');
    expect(deviceValue(speakers)).toBe('Studio Display (output)');
    expect(deviceName('AirPods (input)')).toBe('AirPods');
    expect(deviceName('Plain')).toBe('Plain');
  });

  test('roles see their own direction', () => {
    expect(devicesFor('microphone', all)).toEqual([airpods, builtIn]);
    expect(devicesFor('system', all)).toEqual([speakers]);
  });

  test('a device that has gone is forgotten', () => {
    const kept = { micDevice: 'AirPods (input)', systemDevice: 'Studio Display (output)' };
    expect(withoutMissingDevices(kept, all)).toBe(kept);
    expect(withoutMissingDevices(kept, [builtIn, speakers])).toEqual({
      micDevice: null,
      systemDevice: 'Studio Display (output)',
    });
  });

  test('an empty listing forgets nothing, and no choice stays no choice', () => {
    const chosen = { micDevice: 'AirPods (input)', systemDevice: null };
    expect(withoutMissingDevices(chosen, [])).toBe(chosen);
    const none = { micDevice: null, systemDevice: null };
    expect(withoutMissingDevices(none, all)).toBe(none);
  });

  test('the row names the chosen device, or the only one there is', () => {
    expect(selectedDeviceLabel('microphone', 'AirPods (input)', all)).toBe('AirPods');
    expect(selectedDeviceLabel('microphone', null, all)).toBe('Default microphone');
    expect(selectedDeviceLabel('microphone', null, [builtIn])).toBe('MacBook Pro Microphone');
    expect(selectedDeviceLabel('system', null, [])).toBe('Default system audio');
  });

  test('categorises Bluetooth headsets for analytics', () => {
    expect(deviceMetadata('AirPods Pro')).toEqual({ isBluetooth: true, category: 'airpods' });
    expect(deviceMetadata('Sony WH-1000XM5')).toEqual({ isBluetooth: true, category: 'bluetooth' });
    expect(deviceMetadata('MacBook Pro Microphone')).toEqual({ isBluetooth: false, category: 'wired' });
    expect(deviceMetadata('default')).toEqual({ isBluetooth: false, category: 'default' });
  });
});
