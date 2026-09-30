'use client';

import { SettingsRouter } from '@/components/settings/SettingsRouter';

/** Settings › Transcription (Language moved there in v4). */
export default function Page() {
  return <SettingsRouter initial="transcription" />;
}
