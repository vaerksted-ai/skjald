'use client';

import React from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { ChevronLeft } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';

const ROUTE_TITLES: Record<string, string> = {
  '/settings': 'Settings',
  '/settings/general': 'General',
  '/settings/recording': 'Recording',
  '/settings/language': 'Language',
  '/settings/models': 'Models',
  '/settings/dictation': 'Dictation',
  '/settings/vocabulary': 'Vocabulary',
  '/settings/developer': 'Developer',
  '/settings/calendar': 'Calendar',
  '/settings/destinations': 'Destinations',
  '/settings/destinations/new': 'New webhook',
  '/import': 'Import audio',
  '/speakers': 'Speakers',
  '/export': 'Export',
  '/settings/retention': 'Keep & delete',
};

/**
 * Top navigation for every iPhone screen except Home (which has its own glass
 * header, see home/IosHomeHeader): a back button and the screen's title. While
 * a recording occupies `/`, there is nowhere to go back to, so it shows only the
 * title.
 */
export function IosTopNav() {
  const pathname = usePathname();
  const router = useRouter();
  const { currentMeeting } = useSidebar();

  const isRoot = pathname === '/';

  // 'intro-call' is the provider's placeholder for "no meeting open" - it would otherwise
  // surface as a "+ New Call" heading when a meeting route is opened directly.
  const openMeetingTitle = currentMeeting && currentMeeting.id !== 'intro-call' ? currentMeeting.title : '';

  let title = ROUTE_TITLES[pathname] ?? '';
  if (isRoot) {
    title = 'Recording';
  } else if (pathname.startsWith('/meeting-details')) {
    title = openMeetingTitle || 'Session';
  } else if (pathname.startsWith('/notes/')) {
    title = openMeetingTitle || 'Note';
  }

  const goBack = () => {
    // router.back() strands the user on a blank page if this route was opened directly
    // (deep link, reload), so fall back to Home when there's no history.
    if (window.history.length > 1) {
      router.back();
    } else {
      router.push('/');
    }
  };

  return (
    <header
      className="relative z-30 flex shrink-0 items-center justify-between gap-2 border-b-[0.5px] border-glass-edge bg-glass px-5 pb-3 backdrop-blur-[26px] backdrop-saturate-[1.8]"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
    >
      <div className="flex min-w-0 items-center gap-1.5">
        {!isRoot && (
          <button
            type="button"
            aria-label="Back"
            onClick={goBack}
            className="-ml-2.5 flex h-11 w-11 shrink-0 items-center justify-center rounded-icon text-ink transition-colors active:bg-surface-raised"
          >
            <ChevronLeft className="h-[19px] w-[19px]" strokeWidth={2} />
          </button>
        )}
        <span className="truncate text-[17px] font-semibold tracking-[-0.015em] text-ink">{title}</span>
      </div>
    </header>
  );
}
