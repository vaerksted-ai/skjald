'use client';

import React, { forwardRef } from 'react';
import { useRouter } from 'next/navigation';
import { Plus, Search, SlidersHorizontal } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { useIosHome } from './IosHomeContext';

/** 38 px visual button inside a 44 px hit target. */
function HeaderButton({
  label,
  onClick,
  tone,
  children,
}: {
  label: string;
  onClick: () => void;
  tone: 'ink' | 'secondary';
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      className={`group -m-[3px] flex h-11 w-11 items-center justify-center ${tone === 'ink' ? 'text-ink' : 'text-ink-secondary'}`}
    >
      <span className="flex h-[38px] w-[38px] items-center justify-center rounded-icon transition-colors group-hover:bg-surface-raised group-active:bg-surface-raised">
        {children}
      </span>
    </button>
  );
}

function TagChip({ label, selected, onClick }: { label: string; selected: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={onClick}
      // The chip is ~34 px tall; the ::after extends its hit area to 44 px.
      className={`relative shrink-0 rounded-full border-[1.5px] px-[13px] py-[7px] text-[14px] font-semibold transition-colors after:absolute after:-inset-y-[6px] after:inset-x-0 after:content-[''] ${
        selected ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-secondary hover:border-ink-muted'
      }`}
    >
      {label}
    </button>
  );
}

/**
 * Home's glass header (design handoff §2): "Today", Search · Plus · Settings,
 * and the tag chips (hidden while the library is empty). Overlays the list,
 * which scrolls underneath the blur.
 */
export const IosHomeHeader = forwardRef<HTMLElement, { onOpenSearch: () => void }>(function IosHomeHeader(
  { onOpenSearch },
  ref,
) {
  const router = useRouter();
  const { tags, sessions, loaded, ui, setTagFilter, openPlus } = useIosHome();
  const libraryEmpty = loaded && sessions.length === 0;

  return (
    <header
      ref={ref}
      className="absolute inset-x-0 top-0 z-30 flex flex-col gap-3 border-b-[0.5px] border-glass-edge bg-glass pb-2.5 shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)] backdrop-blur-[26px] backdrop-saturate-[1.8]"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
    >
      <div className="flex items-center justify-between px-5">
        <h1 className="text-page-title text-ink">Today</h1>
        <div className="flex gap-1.5">
          <HeaderButton
            label="Search"
            tone="secondary"
            onClick={() => {
              Analytics.trackButtonClick('search', 'ios_home');
              onOpenSearch();
            }}
          >
            <Search className="h-[19px] w-[19px]" strokeWidth={1.8} />
          </HeaderButton>
          <HeaderButton label="Record or import" tone="ink" onClick={openPlus}>
            <Plus className="h-5 w-5" strokeWidth={2} />
          </HeaderButton>
          <HeaderButton
            label="Settings"
            tone="secondary"
            onClick={() => {
              Analytics.trackButtonClick('settings', 'ios_home');
              router.push('/settings');
            }}
          >
            <SlidersHorizontal className="h-[19px] w-[19px]" strokeWidth={1.8} />
          </HeaderButton>
        </div>
      </div>
      {!libraryEmpty && (
        <div className="no-scrollbar -my-1.5 flex gap-[7px] overflow-x-auto px-5 py-1.5">
          <TagChip label="All" selected={ui.tagFilter === null} onClick={() => setTagFilter(null)} />
          {tags.map((t) => (
            <TagChip
              key={t.name}
              label={t.name}
              selected={!!ui.tagFilter && ui.tagFilter.toLowerCase() === t.name.toLowerCase()}
              onClick={() => setTagFilter(t.name)}
            />
          ))}
        </div>
      )}
    </header>
  );
});
