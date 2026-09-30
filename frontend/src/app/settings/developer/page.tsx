'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Connections › Webhooks and local API › Developer. */
export default function Page() {
  return <SettingsRouter initial="developer" />;
}
