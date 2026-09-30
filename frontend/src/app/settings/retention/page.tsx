'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Privacy & data (Keep & delete moved there in v4). */
export default function Page() {
  return <SettingsRouter initial="privacy" />;
}
