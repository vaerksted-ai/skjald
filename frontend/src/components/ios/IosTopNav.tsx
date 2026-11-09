'use client';

import React from 'react';
import { usePathname, useRouter } from 'next/navigation';
import { ChevronLeft } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { isSettingsShellPath } from '@/components/settings/model';

const ROUTE_TITLES: Record<string, string> = {
  '/import': 'Import audio',
  '/speakers': 'Speakers',
};

/**
 * Top navigation for every iPhone screen except Home (which has its own glass
 * header, see home/IosHomeHeader): a round glass back button and the screen's title
 * on a scroll-edge fade, the same top as the Session screen. While
 * a recording occupies `/`, there is nowhere to go back to, so it shows only the
 * title. Settings draws its own glass back button and title (IosSettingsScreen), so
 * this steps aside on its routes.
 */
export function IosTopNav() {
  const pathname = usePathname();
  const router = useRouter();
  const { currentMeeting } = useSidebar();

  const isRoot = pathname === '/';
  if (isSettingsShellPath(pathname)) return null;

  // 'intro-call' is the provider's placeholder for "no meeting open" - it would otherwise
  // surface as a "+ New Call" heading when a meeting route is opened directly.
  const openMeetingTitle = currentMeeting && currentMeeting.id !== 'intro-call' ? currentMeeting.title : '';

  let title = ROUTE_TITLES[pathname] ?? '';
  if (isRoot) {
    title = 'Recording';
  } else if (pathname.startsWith('/meeting-details')) {
    title = openMeetingTitle || 'Session';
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
      className="scroll-edge-top relative z-30 shrink-0 px-4 pb-3"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 8px)' }}
    >
      <div className="flex min-w-0 items-center gap-2.5">
        {!isRoot && (
          <button
            type="button"
            aria-label="Back"
            onClick={goBack}
            className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-ink"
          >
            <ChevronLeft aria-hidden className="h-[19px] w-[19px]" strokeWidth={1.9} />
          </button>
        )}
        <span className="min-w-0 truncate text-[1rem] font-semibold tracking-[-0.015em] text-ink">{title}</span>
      </div>
    </header>
  );
}
