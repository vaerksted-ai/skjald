'use client';

import React, { forwardRef } from 'react';
import { useRouter } from 'next/navigation';
import { Search, Upload } from 'lucide-react';
import { SlidersIcon } from '@/components/brand/SlidersIcon';
import Analytics from '@/lib/analytics';
import { Wordmark } from '@/components/brand/Logo';
import { useImportDialog } from '@/contexts/ImportDialogContext';
import { useIosHome } from './IosHomeContext';
import { HomeSearchField } from './HomeSearchField';

/**
 * Home's top bar (design handoff v5, iPhone "Home"): the wordmark with its mark, a
 * search icon, the import button and the settings button. Search opens an inline field
 * that replaces the wordmark; Cancel (cyan) closes it. It overlays the list on a
 * scroll-edge fade; the list scrolls underneath it.
 */
export const IosHomeHeader = forwardRef<HTMLElement>(function IosHomeHeader(_props, ref) {
  const router = useRouter();
  const { search, setSearch } = useIosHome();
  const { openImportDialog } = useImportDialog();
  const searchOpen = search !== null;

  return (
    <header
      ref={ref}
      className="absolute inset-x-0 top-0 z-30 px-7 pb-2"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 14px)' }}
    >
      {/* The fade runs a little past the header so the list has faded out by the time
          it is no longer covered; it sits under the status bar and under the controls. */}
      <div aria-hidden className="scroll-edge-top pointer-events-none absolute inset-x-0 -bottom-5 top-0 -z-10" />
      <div className="flex min-h-11 items-center justify-between gap-2.5">
        {searchOpen ? (
          <HomeSearchField />
        ) : (
          <>
            <Wordmark size={34} />
            <span className="flex gap-1.5">
              <button
                type="button"
                aria-label="Search"
                onClick={() => {
                  Analytics.trackButtonClick('search', 'ios_home');
                  setSearch('');
                }}
                className="flex h-11 w-11 items-center justify-center rounded-full text-ink-muted transition-colors hover:text-cyan"
              >
                <Search aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
              </button>
              <button
                type="button"
                aria-label="Import a recording"
                onClick={() => {
                  Analytics.trackButtonClick('import', 'ios_home');
                  openImportDialog();
                }}
                className="glass press flex h-11 w-11 items-center justify-center text-cyan transition-colors hover:border-cyan"
              >
                <Upload aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
              </button>
              <button
                type="button"
                aria-label="Settings"
                onClick={() => {
                  Analytics.trackButtonClick('settings', 'ios_home');
                  router.push('/settings');
                }}
                className="glass press flex h-11 w-11 items-center justify-center text-fg transition-colors hover:border-cyan"
              >
                <SlidersIcon className="h-[18px] w-[18px]" />
              </button>
            </span>
          </>
        )}
      </div>
    </header>
  );
});
