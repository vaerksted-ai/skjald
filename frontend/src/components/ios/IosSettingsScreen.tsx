'use client';

import { useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { ShieldCheck } from 'lucide-react';
import { getVersion } from '@tauri-apps/api/app';
import { invoke } from '@tauri-apps/api/core';
import { useConfig } from '@/contexts/ConfigContext';
import { languageName } from '@/components/TranscriptionLanguageSelector';
import { calendarService } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { sessionService } from '@/services/sessionService';
import { Eyebrow, IosSwitch, NavRow } from './iosUi';
import { IosDeleteDialog } from './home/IosDeleteDialog';
import { RetentionView, retentionSummary } from './settings/IosRetentionScreen';

function formatBytes(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  return `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;
}

interface Voice {
  named: boolean;
}

/**
 * The iPhone Settings (design prototype, "lean"): the on-device promise,
 * Language & audio, Destinations, then Calendar and Speakers. Models,
 * dictation and vocabulary are not part of release 1 and are left out here;
 * their routes still exist. Renders no header of its own - IosTopNav supplies it.
 */
export function IosSettingsScreen() {
  const router = useRouter();
  const { selectedLanguage } = useConfig();
  const [version, setVersion] = useState<string | null>(null);
  const [destSummary, setDestSummary] = useState('');
  const [calendarMeta, setCalendarMeta] = useState('');
  const [speakersMeta, setSpeakersMeta] = useState('');
  const [retention, setRetention] = useState<RetentionView | null>(null);
  const [storage, setStorage] = useState<{ sessions: number; bytes: number; audioBytes: number } | null>(null);
  const [confirmFreeUp, setConfirmFreeUp] = useState(false);
  const [freed, setFreed] = useState(false);

  const loadStorage = () => {
    invoke<RetentionView>('api_get_retention')
      .then(setRetention)
      .catch(() => {});
    invoke<{ sessions: number; bytes: number; audioBytes: number }>('api_get_storage')
      .then(setStorage)
      .catch(() => {});
  };

  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => {});
    Promise.all([
      sessionService.listDestinations().catch(() => []),
      invoke<{ enabled: boolean }>('api_get_local_api_status').catch(() => ({ enabled: false })),
    ]).then(([dests, api]) =>
      setDestSummary(
        `${dests.length} ${dests.length === 1 ? 'webhook' : 'webhooks'} · local API ${api.enabled ? 'on' : 'off'}`,
      ),
    );
    Promise.all([
      calendarService.getStatus().catch(() => null),
      microsoftCalendarService.getStatus().catch(() => null),
    ]).then(([google, microsoft]) =>
      setCalendarMeta(google || microsoft ? 'Read-only · shows today in the list' : 'No access'),
    );
    loadStorage();
    invoke<Voice[]>('api_list_voices')
      .then((voices) => setSpeakersMeta(`${voices.filter((v) => v.named).length} of ${voices.length} named`))
      .catch(() => {});
  }, []);

  const language = selectedLanguage === 'auto' ? 'Auto' : languageName(selectedLanguage);

  return (
    <div className="px-5 pb-16">
      <div className="flex items-center gap-3 border-b border-hairline py-5">
        <ShieldCheck aria-hidden className="h-5 w-5 shrink-0 text-ink" strokeWidth={1.8} />
        <div className="flex-1">
          <div className="text-[16px] font-semibold text-ink">Processing stays on this device</div>
          <div className="mt-[3px] text-[14.5px] leading-[1.45] text-ink-secondary">
            No account, no upload, no meeting bot.
          </div>
        </div>
      </div>
      <NavRow title="Language & audio" meta={language} onClick={() => router.push('/settings/language')} />
      <NavRow title="Destinations" meta={destSummary} onClick={() => router.push('/settings/destinations')} />
      <button
        type="button"
        role="switch"
        aria-checked={!!retention?.settings.deleteAudioAfterOutcome}
        onClick={async () => {
          const next = !retention?.settings.deleteAudioAfterOutcome;
          setRetention(await invoke<RetentionView>('api_set_retention', { deleteAudioAfterOutcome: next }));
        }}
        className="flex w-full items-center gap-4 border-b border-hairline py-[18px] text-left"
      >
        <span className="flex-1">
          <span className="block text-[16px] font-semibold text-ink">Delete audio after the outcome</span>
          <span className="mt-[3px] block text-[14.5px] leading-[1.45] text-ink-secondary">
            Keeps the text, drops the recording.
          </span>
        </span>
        <IosSwitch on={!!retention?.settings.deleteAudioAfterOutcome} />
      </button>
      <button
        type="button"
        onClick={() => !freed && storage?.audioBytes && setConfirmFreeUp(true)}
        className="flex w-full items-center gap-3 border-b border-hairline py-[18px] text-left"
      >
        <span className="flex-1">
          <span className="block text-[16px] font-semibold text-ink">Storage</span>
          <span className="mt-1 block font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">
            {storage
              ? `${storage.sessions} ${storage.sessions === 1 ? 'session' : 'sessions'} · ${formatBytes(storage.bytes)}`
              : ''}
          </span>
        </span>
        {(freed || !!storage?.audioBytes) && (
          <span className="text-[14.5px] font-semibold text-accent">{freed ? 'Audio cleared' : 'Free up'}</span>
        )}
      </button>

      <Eyebrow className="pb-0.5 pt-7">More</Eyebrow>
      <NavRow topBorder title="Calendar" meta={calendarMeta} onClick={() => router.push('/settings/calendar')} />
      <NavRow title="Speakers" meta={speakersMeta} onClick={() => router.push('/speakers')} />
      <NavRow
        title="Keep & delete"
        meta={retention ? retentionSummary(retention) : ''}
        onClick={() => router.push('/settings/retention')}
      />

      <div className="pt-[26px] font-mono text-[11px] uppercase tracking-[0.12em] text-ink-muted">
        Skjald {version ?? ''} · on-device · MIT
      </div>

      <IosDeleteDialog
        title={confirmFreeUp ? 'every recording' : null}
        heading="Delete every recording?"
        body="Transcripts, outcomes and notes stay. Sessions on hold keep their recording."
        onKeep={() => setConfirmFreeUp(false)}
        onDelete={async () => {
          setConfirmFreeUp(false);
          await invoke('api_free_up_audio').catch(() => {});
          setFreed(true);
          loadStorage();
        }}
      />
    </div>
  );
}
