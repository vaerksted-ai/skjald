'use client';

import { useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { ChevronRight } from 'lucide-react';
import { getVersion } from '@tauri-apps/api/app';

interface NavRow {
  label: string;
  meta: string;
  path: string;
}

interface Section {
  title: string;
  rows: NavRow[];
}

const SECTIONS: Section[] = [
  {
    title: 'Preferences',
    rows: [
      { label: 'General', meta: 'Startup, notifications, storage', path: '/settings/general' },
      { label: 'Recording', meta: 'Audio devices & quality', path: '/settings/recording' },
    ],
  },
  {
    title: 'AI models',
    rows: [
      { label: 'Transcription', meta: 'Speech-to-text engine & language', path: '/settings/transcription' },
      { label: 'Summary', meta: 'Model used for meeting summaries', path: '/settings/summary' },
      { label: 'Dictation', meta: 'Voice-to-text keyboard shortcut', path: '/settings/dictation' },
    ],
  },
  {
    title: 'Integrations',
    rows: [
      { label: 'Calendar', meta: 'Google & Outlook', path: '/settings/calendar' },
      { label: 'Developer', meta: 'Webhooks & local API', path: '/settings/developer' },
    ],
  },
  {
    title: 'Other',
    rows: [{ label: 'Beta features', meta: 'Experimental, opt-in', path: '/settings/beta' }],
  },
];

function SectionHeader({ children, first }: { children: string; first?: boolean }) {
  return (
    <div
      className={`mono-label px-5 pb-2 pt-6 text-muted-foreground ${first ? '' : 'border-t border-border'}`}
    >
      {children}
    </div>
  );
}

function SettingsNavRow({ row, onClick }: { row: NavRow; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-3 border-t border-border px-5 py-[15px] text-left active:bg-muted"
    >
      <span className="min-w-0 flex-1">
        <span className="block text-[16px] font-semibold tracking-[-0.01em] text-foreground">
          {row.label}
        </span>
        <span className="mono-label mt-[3px] block text-muted-foreground">{row.meta}</span>
      </span>
      <ChevronRight className="h-[17px] w-[17px] shrink-0 text-muted-foreground" strokeWidth={2} />
    </button>
  );
}

/**
 * The iPhone Settings screen: a flat, grouped list matching the iOS design language
 * (mono-label section headers, chevron nav rows) instead of desktop's horizontal tab
 * strip. Each row pushes to its own route rendering the same settings component
 * desktop uses - this only restyles navigation, it doesn't change what's configurable.
 * Renders no header of its own - IosTopNav supplies the back button + "Settings" title.
 */
export function IosSettingsScreen() {
  const router = useRouter();
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    getVersion().then(setVersion).catch(() => {});
  }, []);

  return (
    <div className="pb-10">
      {SECTIONS.map((section, index) => (
        <div key={section.title}>
          <SectionHeader first={index === 0}>{section.title}</SectionHeader>
          {section.rows.map((row) => (
            <SettingsNavRow key={row.path} row={row} onClick={() => router.push(row.path)} />
          ))}
        </div>
      ))}

      <div className="mono-label border-t border-border px-5 pb-0 pt-6 text-muted-foreground">
        {version ? `Skjald ${version}` : 'Skjald'}
      </div>
    </div>
  );
}
