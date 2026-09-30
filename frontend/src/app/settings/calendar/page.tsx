'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Calendar (the route kept from before v5). */
export default function Page() {
  return <SettingsRouter initial="calendar" />;
}
