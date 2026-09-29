'use client';

import { useEffect } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useConfig } from '@/contexts/ConfigContext';
import { IosSettingsScreen } from '@/components/ios/IosSettingsScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { DeskSettings } from '@/components/desk/DeskSettings';

export default function SettingsPage() {
  const isIOSPhone = useIsIOSPhone();
  const { setTranscriptModelConfig } = useConfig();

  // Load saved transcript configuration on mount
  useEffect(() => {
    const loadTranscriptConfig = async () => {
      try {
        const config = await invoke('api_get_transcript_config') as any;
        if (config) {
          console.log('Loaded saved transcript config:', config);
          setTranscriptModelConfig({
            provider: config.provider || 'localWhisper',
            model: config.model || 'large-v3',
            apiKey: config.apiKey || null
          });
        }
      } catch (error) {
        console.error('Failed to load transcript config:', error);
      }
    };
    loadTranscriptConfig();
  }, [setTranscriptModelConfig]);

  if (isIOSPhone) {
    return <IosSettingsScreen />;
  }

  return <DeskSettings />;
}
