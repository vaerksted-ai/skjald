'use client';

import React from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { Calendar, ChevronLeft, Search, SlidersHorizontal } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import Analytics from '@/lib/analytics';

const ROUTE_TITLES: Record<string, string> = {
  '/settings': 'Settings',
  '/settings/general': 'General',
  '/settings/recording': 'Recording',
  '/settings/transcription': 'Transcription',
  '/settings/summary': 'Summary',
  '/settings/dictation': 'Dictation',
  '/settings/developer': 'Developer',
  '/settings/beta': 'Beta features',
  '/settings/calendar': 'Calendar',
  '/transcripts': 'Transcripts',
  '/dictionary': 'Dictionary',
  '/calendar': 'Calendar',
};

/**
 * Top navigation for the iPhone shell: the root route gets the "Sessions" title plus
 * the three actions (calendar, search, settings); every other route gets a back button
 * and the screen's title, matching the iOS design.
 */
export function IosTopNav({ onOpenSearch }: { onOpenSearch: () => void }) {
  const pathname = usePathname();
  const router = useRouter();
  const { currentMeeting } = useSidebar();

  const isRoot = pathname === '/';

  // 'intro-call' is the provider's placeholder for "no meeting open" - it would otherwise
  // surface as a "+ New Call" heading when a meeting route is opened directly.
  const openMeetingTitle =
    currentMeeting && currentMeeting.id !== 'intro-call' ? currentMeeting.title : '';

  let title = ROUTE_TITLES[pathname] ?? '';
  if (isRoot) {
    title = 'Sessions';
  } else if (pathname.startsWith('/meeting-details')) {
    title = openMeetingTitle || 'Session';
  } else if (pathname.startsWith('/notes/')) {
    title = openMeetingTitle || 'Note';
  }

  const goBack = () => {
    // router.back() strands the user on a blank page if this route was opened directly
    // (deep link, reload), so fall back to the sessions list when there's no history.
    if (window.history.length > 1) {
      router.back();
    } else {
      router.push('/');
    }
  };

  const actionClass =
    'flex h-[38px] w-[38px] items-center justify-center rounded-[10px] text-muted-foreground transition-colors active:bg-muted';

  return (
    <header
      className="relative z-30 flex shrink-0 items-center justify-between gap-2 border-b border-border/70 bg-background/70 px-5 pb-3 backdrop-blur-xl backdrop-saturate-150"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
    >
      {isRoot ? (
        <>
          <h1 className="truncate text-[21px] font-bold tracking-[-0.025em] text-foreground">
            {title}
          </h1>
          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              aria-label="Calendar"
              className={actionClass}
              onClick={() => {
                Analytics.trackButtonClick('calendar', 'ios_nav');
                router.push('/calendar');
              }}
            >
              <Calendar className="h-[19px] w-[19px]" strokeWidth={1.8} />
            </button>
            <button
              type="button"
              aria-label="Search"
              className={actionClass}
              onClick={() => {
                Analytics.trackButtonClick('search', 'ios_nav');
                onOpenSearch();
              }}
            >
              <Search className="h-[19px] w-[19px]" strokeWidth={1.8} />
            </button>
            <button
              type="button"
              aria-label="Settings"
              className={actionClass}
              onClick={() => {
                Analytics.trackButtonClick('settings', 'ios_nav');
                router.push('/settings');
              }}
            >
              <SlidersHorizontal className="h-[19px] w-[19px]" strokeWidth={1.8} />
            </button>
          </div>
        </>
      ) : (
        <div className="flex min-w-0 items-center gap-1.5">
          <button
            type="button"
            aria-label="Back"
            onClick={goBack}
            className="-ml-2 flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] text-foreground transition-colors active:bg-muted"
          >
            <ChevronLeft className="h-[19px] w-[19px]" strokeWidth={2} />
          </button>
          <span className="truncate text-[17px] font-semibold tracking-[-0.015em] text-foreground">
            {title}
          </span>
        </div>
      )}
    </header>
  );
}
