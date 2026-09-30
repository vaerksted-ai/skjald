import { describe, expect, test } from 'bun:test';

import { activeInterruption, interruptionCopy } from '../../src/lib/interruptionCopy';

describe('interruptionCopy', () => {
  test('a call on the iPhone and iPad', () => {
    expect(interruptionCopy({ cause: 'call', mac: false, deviceName: 'iPhone', batteryLevel: null })).toEqual({
      eyebrow: 'Paused · a FaceTime call took the microphone',
      title: 'A call has the microphone.',
      body: 'Skjald kept everything up to this point and resumes on its own when the call ends. Or resume now if the call is over.',
      primary: 'Resume now',
      tone: 'muted',
    });
  });

  test('another app on the Mac', () => {
    const copy = interruptionCopy({ cause: 'call', mac: true, deviceName: 'Mac', batteryLevel: null });
    expect(copy.eyebrow).toBe('Paused · another app took the microphone');
    expect(copy.title).toBe('Another app has the microphone.');
    expect(copy.body).toBe(
      'Skjald kept everything up to this point and resumes on its own when the microphone is free. Or resume now if the other app is done with it.',
    );
    expect(copy.primary).toBe('Resume now');
  });

  test('a low battery names the level and the device and keeps recording', () => {
    expect(interruptionCopy({ cause: 'battery', mac: false, deviceName: 'iPad', batteryLevel: 0.08 })).toEqual({
      eyebrow: 'Recording · battery at 8%',
      title: 'The iPad may not last the meeting.',
      body: 'Recording continues. Plug in if you can, or stop now and keep what you have. The outcome is written either way, once there is power.',
      primary: 'Keep recording',
      tone: 'signal',
    });
  });

  test('the battery level is rounded to a whole percent', () => {
    expect(interruptionCopy({ cause: 'battery', mac: false, deviceName: 'iPhone', batteryLevel: 0.0949 }).eyebrow).toBe(
      'Recording · battery at 9%',
    );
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
