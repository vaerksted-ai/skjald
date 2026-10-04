'use client';

import { useCallback, useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { processOnService } from '@/services/processOnService';
import type { Transcript } from '@/types';
import { useConfig } from '@/contexts/ConfigContext';
import { MEETING_LANGUAGES, type MeetingLanguage } from '@/lib/meetingLanguage';
import {
  hardToHear,
  longNotice,
  longRecording,
  noisyNotice,
  storageLow,
  storageNotice,
  type RecordingNotice,
  type RecordingNoticeKind,
} from '@/lib/recordingNotices';

// The meeting's language, for the recording in progress. Module state so the phone and the
// desk screen share one; it goes back to the default language (Settings > Language, Auto-detect
// unless one is picked there) whenever a recording is not running.
let choice: MeetingLanguage = 'auto';
const listeners = new Set<() => void>();
const setChoice = (next: MeetingLanguage) => {
  if (choice === next) return;
  choice = next;
  listeners.forEach((l) => l());
};

/**
 * "Language of this meeting": the current choice and a setter that tells the transcription
 * engine (applies to the chunks that follow). Resets to the default language from Settings for
 * every new recording (the core resets too, when a recording starts, and then falls back to
 * that same default).
 */
export function useMeetingLanguage(isRecording: boolean): [MeetingLanguage, (next: MeetingLanguage) => void] {
  const current = useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => choice,
    () => 'auto' as MeetingLanguage,
  );
  const { selectedLanguage } = useConfig();
  const fallback: MeetingLanguage = MEETING_LANGUAGES.find((o) => o.id === selectedLanguage)?.id ?? 'auto';
  useEffect(() => {
    if (!isRecording) setChoice(fallback);
  }, [isRecording, fallback]);
  const pick = useCallback((next: MeetingLanguage) => {
    const previous = choice;
    setChoice(next);
    invoke('set_recording_language', { language: next }).catch((error) => {
      console.warn('[recording] could not change the meeting language:', error);
      setChoice(previous);
    });
  }, []);
  return [current, pick];
}

const STORAGE_POLL_MS = 60_000;

/**
 * The recovery states the core can see while recording: storage almost full (free space
 * where recordings are kept, checked every minute), hard to hear (most of the last spoken
 * lines were ones the engine was unsure of) and two hours in. One at a time, most urgent
 * first; once answered a state stays away for this recording.
 */
export function useRecordingHealth({
  isRecording,
  seconds,
  transcripts,
  device,
  batteryLevel,
}: {
  isRecording: boolean;
  seconds: number;
  transcripts: Transcript[];
  /** "phone", "iPad", "Mac": the device's name in the copy. */
  device: string;
  batteryLevel: number | null;
}): { notice: RecordingNotice | null; dismiss: (kind: RecordingNoticeKind) => void } {
  const [freeBytes, setFreeBytes] = useState<number | null>(null);
  const [dismissed, setDismissed] = useState<Set<RecordingNoticeKind>>(() => new Set());

  useEffect(() => {
    if (!isRecording) {
      setDismissed(new Set());
      setFreeBytes(null);
      return;
    }
    let live = true;
    const check = () =>
      invoke<{ freeBytes: number | null }>('recording_storage_status')
        .then((s) => live && setFreeBytes(s.freeBytes))
        .catch(() => {});
    check();
    const timer = setInterval(check, STORAGE_POLL_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [isRecording]);

  const confidences = useMemo(
    () => transcripts.filter((t) => !t.is_partial).map((t) => t.confidence),
    [transcripts],
  );
  const noisy = hardToHear(confidences);
  const long = longRecording(seconds);

  const dismiss = useCallback((kind: RecordingNoticeKind) => setDismissed((d) => new Set(d).add(kind)), []);

  let notice: RecordingNotice | null = null;
  if (isRecording) {
    if (storageLow(freeBytes) && !dismissed.has('storage')) notice = storageNotice(freeBytes as number, device);
    else if (long && !dismissed.has('long')) notice = longNotice(batteryLevel, device);
    else if (noisy && !dismissed.has('noisy')) notice = noisyNotice(device);
  }
  return { notice, dismiss };
}

/**
 * Where the audio is processed, for the status label: "cloud" when Process on resolves to
 * Cloud, otherwise `local` ("on device", or "on this Mac" on the desk). Cloud cannot be
 * saved until a backend exists, so this stays local for now.
 */
export function useProcessingWhere(local: string): string {
  const [cloud, setCloud] = useState(false);
  useEffect(() => {
    let live = true;
    processOnService
      .get()
      .then((s) => live && setCloud(s.effective === 'cloud'))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  return cloud ? 'cloud' : local;
}
