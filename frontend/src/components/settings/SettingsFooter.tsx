'use client';

import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { deviceWordNow, type DeviceKind } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';
import { ENABLE_SKJALD_CLOUD } from './model';
import { settingsPromiseLine } from './privacy';
import type { ProcessingRecord } from '@/services/privacyService';

const OS_NAME: Record<DeviceKind, string> = { iphone: 'iOS', ipad: 'iPadOS', mac: 'macOS', other: '' };

/**
 * The foot of Settings: what this device promises, then "Skjald 0.4.2 · macOS · on-device
 * build" (prototype `versionLine`).
 *
 * The prototype's "Audio never leaves the phone. Cloud only syncs the text." is a promise, so it
 * is shown only while it is true: `settingsPromiseLine` reads the processing record and says which
 * text or audio goes where when a cloud model is chosen. Until the record is read, no promise.
 */
export function SettingsFooter({
  device,
  record,
  className,
}: {
  device: DeviceKind;
  record: ProcessingRecord | null;
  className?: string;
}) {
  const [version, setVersion] = useState('');
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);
  // The word for the device is read after mount (the static HTML has no device).
  const [word, setWord] = useState('phone');
  useEffect(() => setWord(deviceWordNow()), []);
  const promise = settingsPromiseLine(record, word, ENABLE_SKJALD_CLOUD);
  return (
    <div className={className}>
      {/* Until the record is read the promise's room is held, so the sheet does not grow under the finger. */}
      {promise ? (
        <p className="text-[0.8125rem] leading-[1.5] text-ink-muted [text-wrap:pretty]">{promise}</p>
      ) : (
        record === null && <div aria-hidden className="h-[39px]" />
      )}
      <div className={cn('font-mono text-[0.75rem] uppercase tracking-[0.1em] text-dim', (promise || record === null) && 'mt-3')}>
        {['Skjald', version, OS_NAME[device], 'on-device build'].filter(Boolean).join(' · ')}
      </div>
    </div>
  );
}
