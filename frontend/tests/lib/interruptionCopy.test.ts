import { describe, expect, test } from 'bun:test';

import { activeInterruption, interruptionNotice } from '../../src/lib/interruptionCopy';

describe('interruptionNotice', () => {
  test('a call on the iPhone and iPad', () => {
    expect(interruptionNotice({ cause: 'call', mac: false, deviceName: 'iPhone', batteryLevel: null, clock: '12:41' })).toEqual({
      text: 'A call came in. Recording paused itself at 12:41. Nothing was lost.',
      primary: 'Resume',
    });
  });

  test('another app on the Mac', () => {
    const notice = interruptionNotice({ cause: 'call', mac: true, deviceName: 'Mac', batteryLevel: null, clock: '03:05' });
    expect(notice.text).toBe('Another app took the microphone. Recording paused itself at 03:05. Nothing was lost.');
    expect(notice.primary).toBe('Resume');
  });

  test('a low battery names the level and the device and keeps recording', () => {
    expect(interruptionNotice({ cause: 'battery', mac: false, deviceName: 'iPad', batteryLevel: 0.08, clock: '40:00' })).toEqual({
      text: 'The iPad is at 8%. Recording continues. Plug in if you can.',
      primary: 'Keep recording',
    });
  });

  test('the battery level is rounded to a whole percent', () => {
    expect(
      interruptionNotice({ cause: 'battery', mac: false, deviceName: 'iPhone', batteryLevel: 0.0949, clock: '01:00' }).text,
    ).toContain('at 9%');
  });
});

describe('activeInterruption', () => {
  test('nothing while neither is on', () => {
    expect(activeInterruption({ interruptedAt: null, lowBattery: null })).toBeNull();
  });

  test('a call at second zero still counts', () => {
    expect(activeInterruption({ interruptedAt: 0, lowBattery: null })).toBe('call');
  });

  test('a call outranks the battery warning', () => {
    expect(activeInterruption({ interruptedAt: 12, lowBattery: 0.08 })).toBe('call');
    expect(activeInterruption({ interruptedAt: null, lowBattery: 0.08 })).toBe('battery');
  });
});
