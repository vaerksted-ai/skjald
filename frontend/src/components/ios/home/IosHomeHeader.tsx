'use client';

import React, { forwardRef } from 'react';
import { useRouter } from 'next/navigation';
import { Search, Settings, Upload } from 'lucide-react';
import Analytics from '@/lib/analytics';
import { useIosHome } from './IosHomeContext';

/** A 44 px icon button inside the header capsule. */
function CapsuleButton({
  label,
  onClick,
  selected = false,
  children,
}: {
  label: string;
  onClick: () => void;
  selected?: boolean;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={selected || undefined}
      onClick={onClick}
      className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-full text-ink transition-colors hover:bg-surface/90 active:bg-lift/70 ${
        selected ? 'bg-lift/70' : ''
      }`}
    >
      {children}
    </button>
  );
}

function TagChip({ label, selected, onClick }: { label: string; selected: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={selected}
      onClick={onClick}
      // The chip is ~28 px tall; the row's vertical padding gives it a 44 px hit area.
      className={`shrink-0 rounded-full border px-[11px] py-[5px] text-[12px] font-semibold transition-colors ${
        selected ? 'border-ink bg-ink text-paper' : 'border-ink/[0.18] text-ink hover:border-ink-muted'
      }`}
    >
      {label}
    </button>
  );
}

/**
 * Home's top bar (design handoff, iPhone "Home"): the large title "Skjald" with one
 * glass capsule of Search · Import · Settings, an inline search field when Search is
 * open, and the tag chips (hidden while the library is empty or results are showing).
 * It overlays the list on a scroll-edge fade; the list scrolls underneath it.
 */
export const IosHomeHeader = forwardRef<HTMLElement>(function IosHomeHeader(_props, ref) {
  const router = useRouter();
  const { tags, sessions, loaded, ui, setTagFilter, search, setSearch } = useIosHome();
  const libraryEmpty = loaded && sessions.length === 0;
  const searchOpen = search !== null;
  const showResults = !!search?.trim();

  return (
    <header
      ref={ref}
      className="absolute inset-x-0 top-0 z-30 flex flex-col gap-3 px-4 pb-2"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 4px)' }}
    >
      {/* The fade runs a little past the header so the list has faded out by the time
          it is no longer covered; it sits under the status bar and under the controls. */}
      <div aria-hidden className="scroll-edge-top pointer-events-none absolute inset-x-0 -bottom-5 top-0 -z-10" />
      <div className="flex items-center gap-0.5">
        <h1 className="flex-1 text-page-title text-ink">Skjald</h1>
        <div className="glass flex p-0.5">
          <CapsuleButton
            label="Search"
            selected={searchOpen}
            onClick={() => {
              Analytics.trackButtonClick('search', 'ios_home');
              setSearch(searchOpen ? null : '');
            }}
          >
            <Search className="h-[18px] w-[18px]" strokeWidth={1.9} />
          </CapsuleButton>
          <CapsuleButton
            label="Import an audio file"
            onClick={() => {
              Analytics.trackButtonClick('import', 'ios_home');
              router.push('/import');
            }}
          >
            <Upload className="h-[19px] w-[19px]" strokeWidth={1.9} />
          </CapsuleButton>
          <CapsuleButton
            label="Settings"
            onClick={() => {
              Analytics.trackButtonClick('settings', 'ios_home');
              router.push('/settings');
            }}
          >
            <Settings className="h-[19px] w-[19px]" strokeWidth={1.9} />
          </CapsuleButton>
        </div>
      </div>
      {searchOpen && (
        <div className="flex animate-fade items-center gap-2">
          <div className="glass flex h-11 min-w-0 flex-1 items-center gap-[9px] px-3.5">
            <Search aria-hidden className="h-[15px] w-[15px] shrink-0 text-ink-muted" strokeWidth={1.9} />
            {/* 16 px: anything smaller makes iOS zoom the page when the field is focused. */}
            <input
              type="text"
              inputMode="search"
              enterKeyHint="search"
              autoFocus
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder="Search sessions and moments"
              aria-label="Search sessions and moments"
              className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none placeholder:text-ink-muted"
            />
          </div>
          <button
            type="button"
            onClick={() => setSearch(null)}
            className="min-h-11 px-1 text-[15px] font-semibold text-accent"
          >
            Cancel
          </button>
        </div>
      )}
      {!libraryEmpty && !showResults && (
        <div className="no-scrollbar -mx-4 -my-2 flex gap-1.5 overflow-x-auto px-4 py-2">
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
