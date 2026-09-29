'use client';

import React, { useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { getVersion } from '@tauri-apps/api/app';
import { RecordingSettings } from '@/components/RecordingSettings';
import { PreferenceSettings } from '@/components/PreferenceSettings';
import { LanguageSettings } from '@/components/LanguageSettings';
import { ModelsSettings } from '@/components/ModelsSettings';
import { DictationSettings } from '@/components/DictationSettings';
import { VocabularySettings } from '@/components/VocabularySettings';
import { CalendarSettings } from '@/components/CalendarSettings';
import { SettingsGroup } from '@/components/settings/SettingsGroup';
import { useConfig } from '@/contexts/ConfigContext';
import { deviceKindNow } from '@/hooks/usePlatform';
import { IosSheet } from '@/components/ios/IosSheet';
import { IosDestinationsScreen } from '@/components/ios/settings/IosDestinationsScreen';
import { IosNewWebhookScreen } from '@/components/ios/settings/IosNewWebhookScreen';
import { IosRetentionScreen } from '@/components/ios/settings/IosRetentionScreen';
import { IosSpeakersScreen } from '@/components/ios/settings/IosSpeakersScreen';
import { deskEyebrow, deskToolbar } from './deskUi';

interface PaneRow {
  key: string;
  label: string;
  meta: string;
}

/**
 * The panes (design prototype SET_NAV), extended with the v2 screens the
 * phone also has: Keep & delete and Speakers. "Developer" is Destinations.
 */
const SECTIONS: { title: string; rows: PaneRow[] }[] = [
  {
    title: 'Preferences',
    rows: [
      { key: 'general', label: 'General', meta: 'Startup, notifications, storage' },
      { key: 'recording', label: 'Recording', meta: 'Audio devices & quality' },
      { key: 'retention', label: 'Keep & delete', meta: 'What is kept, and for how long' },
    ],
  },
  {
    title: 'AI models',
    rows: [
      { key: 'language', label: 'Language', meta: 'Transcription, summary & dictation' },
      { key: 'models', label: 'Models', meta: 'Transcription & summary models' },
      { key: 'speakers', label: 'Speakers', meta: 'Voices you have named' },
      { key: 'dictation', label: 'Dictation', meta: 'Voice-to-text shortcut' },
      { key: 'vocabulary', label: 'Vocabulary', meta: 'Learned words & corrections' },
    ],
  },
  {
    title: 'Integrations',
    rows: [
      { key: 'calendar', label: 'Calendar', meta: 'Google & Outlook' },
      { key: 'destinations', label: 'Destinations', meta: 'Webhooks, rules & local API' },
    ],
  },
];

const ALL_ROWS = SECTIONS.flatMap((s) => s.rows);

/**
 * Settings on iPad/Mac (design handoff §15): master-detail in the detail pane
 * - the list and the pane together - under a toolbar with Done.
 */
export function DeskSettings({ initialKey = 'general' }: { initialKey?: string }) {
  const router = useRouter();
  const { transcriptModelConfig, setTranscriptModelConfig } = useConfig();
  const [active, setActive] = useState(ALL_ROWS.some((r) => r.key === initialKey) ? initialKey : 'general');
  const [addingWebhook, setAddingWebhook] = useState(false);
  const [destinationsKey, setDestinationsKey] = useState(0);
  const [version, setVersion] = useState('');
  const [osName, setOsName] = useState('');

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
    const kind = deviceKindNow();
    setOsName(kind === 'mac' ? 'macOS' : kind === 'ipad' ? 'iPadOS' : '');
  }, []);

  const crumb = ALL_ROWS.find((r) => r.key === active)?.label ?? 'General';
  const close = () => {
    if (window.history.length > 1) router.back();
    else router.push('/');
  };

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-surface animate-in fade-in duration-200">
      <div className={deskToolbar}>
        <div className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink">Settings</div>
        <div className="font-mono text-[10.5px] uppercase tracking-[0.1em] text-ink-muted">{crumb}</div>
        <button
          type="button"
          onClick={close}
          className="ml-auto h-[34px] rounded-[11px] bg-ink px-4 text-[13.5px] font-semibold text-surface shadow-[inset_0_1px_0_rgba(255,255,255,0.22)] hover:bg-ink/90"
        >
          Done
        </button>
      </div>

      <div className="flex min-h-0 flex-1">
        <nav
          aria-label="Settings"
          className="w-[246px] shrink-0 overflow-y-auto border-r-[0.5px] border-ink/[0.12] bg-surface-raised/40 px-3 pb-6 pt-1.5"
        >
          {SECTIONS.map((section) => (
            <div key={section.title}>
              <div className={`${deskEyebrow} px-2.5 pb-1.5 pt-4`}>{section.title}</div>
              {section.rows.map((row) => {
                const on = row.key === active;
                return (
                  <button
                    key={row.key}
                    type="button"
                    onClick={() => setActive(row.key)}
                    aria-current={on ? 'page' : undefined}
                    className={`mb-0.5 block w-full rounded-[11px] border-[0.5px] px-[11px] py-[9px] text-left ${
                      on
                        ? 'border-ink/[0.14] bg-lift/[0.82] shadow-[0_2px_8px_rgba(17,17,16,0.08),inset_0_1px_0_rgba(255,255,255,0.9)]'
                        : 'border-transparent hover:bg-lift/[0.55]'
                    }`}
                  >
                    <span className="block text-[14px] font-semibold tracking-[-0.01em] text-ink">{row.label}</span>
                    <span className="mt-[3px] block font-mono text-[10px] uppercase tracking-[0.06em] text-ink-muted">
                      {row.meta}
                    </span>
                  </button>
                );
              })}
            </div>
          ))}
        </nav>

        <div className="relative min-w-0 flex-1 overflow-y-auto px-[30px] pb-[60px] pt-[26px]">
          <div className="max-w-[620px]">
            {active === 'general' && <PreferenceSettings />}
            {active === 'recording' && <RecordingSettings />}
            {active === 'retention' && <IosRetentionScreen />}
            {active === 'language' && <LanguageSettings />}
            {active === 'models' && (
              <ModelsSettings
                transcriptModelConfig={transcriptModelConfig}
                setTranscriptModelConfig={setTranscriptModelConfig}
              />
            )}
            {active === 'speakers' && <IosSpeakersScreen meetingId={null} hideDone />}
            {active === 'dictation' && <DictationSettings />}
            {active === 'vocabulary' && <VocabularySettings />}
            {active === 'calendar' && (
              <SettingsGroup title="Calendars">
                <CalendarSettings provider="google" />
                <CalendarSettings provider="microsoft" />
              </SettingsGroup>
            )}
            {active === 'destinations' && (
              <IosDestinationsScreen key={destinationsKey} onAdd={() => setAddingWebhook(true)} />
            )}
            <div className="mt-8 border-t border-hairline pt-1.5 font-mono text-[10px] uppercase tracking-[0.1em] text-ink-muted">
              {['Skjald', version, osName, 'on-device build'].filter(Boolean).join(' · ')}
            </div>
          </div>
        </div>
      </div>

      <IosSheet open={addingWebhook} onClose={() => setAddingWebhook(false)} label="New webhook" width={540}>
        <div className="max-h-[calc(100vh-160px)] overflow-y-auto">
          <IosNewWebhookScreen
            inDialog
            onDone={() => {
              setAddingWebhook(false);
              setDestinationsKey((k) => k + 1);
            }}
          />
        </div>
      </IosSheet>
    </div>
  );
}
