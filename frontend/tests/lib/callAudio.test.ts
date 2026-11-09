import { describe, expect, test } from 'bun:test';

import {
  CALL_AUDIO_SHEET_HINT,
  CALL_AUDIO_UNSUPPORTED,
  callAudioView,
  hearsSystemAudio,
  touchCallAudioDescription,
} from '../../src/lib/callAudio';

describe('capture call audio', () => {
  test('hidden when unsupported, whatever the recording does', () => {
    expect(callAudioView(CALL_AUDIO_UNSUPPORTED, true).visible).toBe(false);
    expect(callAudioView({ supported: false, state: 'live' }, true).visible).toBe(false);
  });
  test('hidden when nothing is recording', () => {
    expect(callAudioView({ supported: true, state: 'off' }, false).visible).toBe(false);
  });
  test('offers the button before a broadcast', () => {
    const v = callAudioView({ supported: true, state: 'off' }, true);
    expect(v.visible).toBe(true);
    expect(v.action).toBe('Capture call audio');
    expect(v.on).toBe(false);
  });
  test('live has no button, only the status', () => {
    const v = callAudioView({ supported: true, state: 'live' }, true);
    expect(v.action).toBeNull();
    expect(v.on).toBe(true);
  });
  test('an ended broadcast says so and offers again', () => {
    const v = callAudioView({ supported: true, state: 'ended' }, true);
    expect(v.action).toBe('Capture call audio again');
    expect(v.line).toContain('stopped');
  });
});

describe('what the copy may claim about hearing a call', () => {
  test('desktops always hear it; iPhone and iPad only in a build with the extension', () => {
    expect(hearsSystemAudio('mac', false)).toBe(true);
    expect(hearsSystemAudio('other', false)).toBe(true);
    expect(hearsSystemAudio('iphone', false)).toBe(false);
    expect(hearsSystemAudio('ipad', false)).toBe(false);
    expect(hearsSystemAudio('iphone', true)).toBe(true);
    expect(hearsSystemAudio('ipad', true)).toBe(true);
  });
  test('the settings row stops saying "cannot" once the build can', () => {
    expect(touchCallAudioDescription('iOS', false)).toContain('iOS cannot record the other side of a call');
    const on = touchCallAudioDescription('iPadOS', true);
    expect(on).not.toContain('cannot record the other side');
    expect(on).toContain('Capture call audio');
  });
  test('the sheet hint names the extension the system sheet shows', () => {
    expect(CALL_AUDIO_SHEET_HINT).toContain('Skjald call audio');
    expect(CALL_AUDIO_SHEET_HINT).toContain('screen is not recorded');
  });
});
