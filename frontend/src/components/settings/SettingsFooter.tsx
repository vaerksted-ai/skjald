'use client';

import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import type { DeviceKind } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';

const OS_NAME: Record<DeviceKind, string> = { iphone: 'iOS', ipad: 'iPadOS', mac: 'macOS', other: '' };

/** "Skjald 0.4.2 · macOS · on-device build" (prototype `versionLine`). */
export function SettingsFooter({ device, className }: { device: DeviceKind; className?: string }) {
  const [version, setVersion] = useState('');
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
  }, []);
  return (
    <div className={cn('font-mono text-[10px] uppercase tracking-[0.1em] text-ink-muted', className)}>
      {['Skjald', version, OS_NAME[device], 'on-device build'].filter(Boolean).join(' · ')}
    </div>
  );
}
