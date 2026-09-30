'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Recording (dictation moved there in v4; the old route still opens it). */
export default function Page() {
  return <SettingsRouter initial="recording" />;
}
