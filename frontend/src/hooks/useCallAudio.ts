'use client';

import { useCallback, useEffect, useState } from 'react';
import { CALL_AUDIO_POLL_MS, CALL_AUDIO_UNSUPPORTED, type CallAudioStatus } from '@/lib/callAudio';
import { callAudioService } from '@/services/callAudioService';

/**
 * The state of call-audio capture while a recording runs. One read when recording starts (a
 * build without the extension answers "unsupported" and nothing else is read), then every two
 * seconds, since the broadcast is started and ended outside the app, in iOS's own sheet and
 * control centre.
 */
export function useCallAudio(recording: boolean): {
  status: CallAudioStatus;
  start: () => Promise<string | null>;
} {
  const [status, setStatus] = useState<CallAudioStatus>(CALL_AUDIO_UNSUPPORTED);

  useEffect(() => {
    if (!recording) {
      setStatus(CALL_AUDIO_UNSUPPORTED);
      return;
    }
    let live = true;
    let timer: ReturnType<typeof setInterval> | undefined;
    const read = async () => {
      const next = await callAudioService.status();
      if (!live) return;
      setStatus((prev) => (prev.supported === next.supported && prev.state === next.state ? prev : next));
      if (!next.supported && timer) {
        clearInterval(timer);
        timer = undefined;
      }
    };
    void read().then(() => {
      if (live) timer = setInterval(read, CALL_AUDIO_POLL_MS);
    });
    return () => {
      live = false;
      if (timer) clearInterval(timer);
    };
  }, [recording]);

  /** Opens the system sheet. Resolves to an error line to show, or null. */
  const start = useCallback(async () => {
    try {
      await callAudioService.startBroadcast();
      return null;
    } catch (e) {
      return typeof e === 'string' && e ? e : 'Could not open the broadcast sheet.';
    }
  }, []);

  return { status, start };
}

let supportedRead: Promise<boolean> | null = null;

/**
 * Whether this build can capture call audio at all (iOS with the broadcast extension). Read once
 * per launch; false until the answer arrives and in every other build, so copy that depends on it
 * starts from the conservative wording ("the room only") and changes only when it is true.
 */
export function useCallAudioSupported(): boolean {
  const [supported, setSupported] = useState(false);
  useEffect(() => {
    let live = true;
    supportedRead ??= callAudioService.status().then((s) => s.supported);
    void supportedRead.then((value) => live && setSupported(value));
    return () => {
      live = false;
    };
  }, []);
  return supported;
}
