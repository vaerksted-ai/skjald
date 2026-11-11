'use client';

import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { deviceWordNow } from '@/hooks/usePlatform';
import { SettingsCard, SettingsNote } from '../rows';

const PRIVACY_URL = 'https://skjald.app/privacy';

/** Settings > About: the version and the privacy policy, together at the bottom of Settings. */
export function AboutPage() {
  const [version, setVersion] = useState('');
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);
  return (
    <>
      <SettingsCard>
        <div className="py-[15px] text-[0.9375rem] text-fg">{version ? `Skjald ${version}` : 'Skjald'}</div>
        <a
          href={PRIVACY_URL}
          target="_blank"
          rel="noreferrer"
          className="flex min-h-11 items-center py-[15px] text-[0.9375rem] font-semibold text-cyan"
        >
          Privacy Policy
        </a>
      </SettingsCard>
      <SettingsNote>{`Meetings stay on this ${deviceWordNow()} unless you choose Skjald Cloud for them.`}</SettingsNote>
    </>
  );
}
