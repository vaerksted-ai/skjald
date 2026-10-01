'use client';

import React, { createContext, useContext, useEffect, useState } from 'react';
import { deviceKindNow, type DeviceKind } from '@/hooks/usePlatform';
import type { SettingsKey } from './model';

/**
 * The device, read after mount so the statically exported HTML and the first
 * client render agree (copy such as "on this iPad" would otherwise mismatch).
 */
export function useSettingsDevice(): DeviceKind {
  const [device, setDevice] = useState<DeviceKind>('other');
  useEffect(() => setDevice(deviceKindNow()), []);
  return device;
}

interface SettingsNav {
  /** Which device this is; pages ask `settingsFeature(feature, device)` what to show. */
  device: DeviceKind;
  /** Go to a page: a sub-page's row, or a link to another group. */
  open: (key: SettingsKey) => void;
}

const SettingsNavContext = createContext<SettingsNav | null>(null);

export const SettingsNavProvider = SettingsNavContext.Provider;

/** For page content that navigates or depends on the device. Only valid under SettingsRouter. */
export function useSettingsNav(): SettingsNav {
  const nav = useContext(SettingsNavContext);
  if (!nav) throw new Error('useSettingsNav must be used inside SettingsRouter');
  return nav;
}
