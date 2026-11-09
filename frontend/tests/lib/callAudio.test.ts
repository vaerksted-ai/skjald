import { describe, expect, test } from 'bun:test';

import { CALL_AUDIO_UNSUPPORTED, callAudioView } from '../../src/lib/callAudio';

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
