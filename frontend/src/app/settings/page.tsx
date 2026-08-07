'use client';

import { useEffect, useState } from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { invoke } from '@tauri-apps/api/core';
import { TranscriptSettings } from '@/components/TranscriptSettings';
import { RecordingSettings } from '@/components/RecordingSettings';
import { PreferenceSettings } from '@/components/PreferenceSettings';
import { SummaryModelSettings } from '@/components/SummaryModelSettings';
import { BetaSettings } from '@/components/BetaSettings';
import { DictationSettings } from '@/components/DictationSettings';
import { WebhookSettings } from '@/components/WebhookSettings';
import { LocalApiSettings } from '@/components/LocalApiSettings';
import { CalendarSettings } from '@/components/CalendarSettings';
import { SettingsGroup } from '@/components/settings/SettingsGroup';
import { SETTINGS_SECTIONS } from '@/components/settings/settingsSections';
import { useConfig } from '@/contexts/ConfigContext';
import { IosSettingsScreen } from '@/components/ios/IosSettingsScreen';
import { useIsIOSPhone } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';

export default function SettingsPage() {
  const isIOSPhone = useIsIOSPhone();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();

  const [activeKey, setActiveKey] = useState('general');
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);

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

  const allRows = SETTINGS_SECTIONS.flatMap((section) => section.rows);

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-background">
      {/* Header + pill tabs - a nicer take on the old underline tab strip, keeping
          navigation at the top rather than IosSettingsScreen's push-nav list. */}
      <div className="sticky top-0 z-10 border-b border-border bg-background">
        <div className="mx-auto max-w-3xl px-6 pt-6">
          <div className="flex items-center justify-between gap-4">
            <h1 className="text-2xl font-semibold tracking-tight">Settings</h1>
            <span className="mono-label text-muted-foreground">
              {version ? `Skjald ${version}` : 'Skjald'}
            </span>
          </div>

          <div className="mt-4 flex flex-wrap gap-1.5 pb-4">
            {allRows.map((row) => (
              <button
                key={row.key}
                type="button"
                onClick={() => setActiveKey(row.key)}
                className={cn(
                  'rounded-full px-4 py-[7px] text-[13px] font-semibold tracking-[-0.01em] transition-colors',
                  activeKey === row.key
                    ? 'bg-foreground text-background'
                    : 'text-muted-foreground hover:bg-muted hover:text-foreground'
                )}
              >
                {row.label}
              </button>
            ))}
          </div>
        </div>
      </div>

      {/* Content */}
      <div className="min-w-0 flex-1 overflow-y-auto" style={{ scrollbarGutter: 'stable' }}>
        <div className="mx-auto max-w-2xl px-6 py-8">
          {activeKey === 'general' && <PreferenceSettings />}
          {activeKey === 'recording' && <RecordingSettings />}
          {activeKey === 'transcription' && (
            <TranscriptSettings
              transcriptModelConfig={transcriptModelConfig}
              setTranscriptModelConfig={setTranscriptModelConfig}
            />
          )}
          {activeKey === 'summary' && <SummaryModelSettings />}
          {activeKey === 'dictation' && <DictationSettings />}
          {activeKey === 'calendar' && (
            <SettingsGroup title="Calendars">
              <CalendarSettings provider="google" />
              <CalendarSettings provider="microsoft" />
            </SettingsGroup>
          )}
          {activeKey === 'developer' && (
            <div className="space-y-8">
              <div>
                <h3 className="mono-label mb-2 text-muted-foreground">Webhooks</h3>
                <WebhookSettings />
              </div>
              <div>
                <h3 className="mono-label mb-2 text-muted-foreground">Local API</h3>
                <LocalApiSettings />
              </div>
            </div>
          )}
          {activeKey === 'beta' && <BetaSettings />}
        </div>
      </div>
    </div>
  );
}
