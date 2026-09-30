'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Connections (Calendar moved there in v4). */
export default function Page() {
  return <SettingsRouter initial="connections" />;
}
