'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Privacy (the route kept from before v5). */
export default function Page() {
  return <SettingsRouter initial="privacy" />;
}
