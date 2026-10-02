'use client';

import React from 'react';
import { useRouter } from 'next/navigation';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { sessionService } from '@/services/sessionService';
import { TimelineSession } from '@/lib/timeline';
import { IosSearchResults } from '../IosSearchResults';
import { useIosHome } from './IosHomeContext';
import { IosDownloadCard } from './IosDownloadCard';
import { HomeList } from './HomeList';
import { EmptyHome } from '@/components/shared/EmptyHome';

/** Where the download card leads until the first-run Install page exists. */
const MODEL_SETTINGS_ROUTE = '/settings/models';

/**
 * Home's own scroll area. It starts at the top of the screen so the list scrolls
 * under the header, padded by the header's measured height (`--ios-header-h`, set by
 * IosShell) and 170 px at the bottom for the floating Record pill and its fade.
 */
function HomeScroll({ children }: { children: React.ReactNode }) {
  return (
    <div
      data-scroll-keep
      className="no-scrollbar flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain px-7 pb-[170px]"
      style={{ paddingTop: 'var(--ios-header-h, 150px)' }}
    >
      {children}
    </div>
  );
}

/**
 * The iPhone Home (design handoff v5): Today's upcoming events, then the groups of
 * sessions. Search replaces it while the inline field has text.
 */
export function IosHomeTimeline() {
  const router = useRouter();
  const { currentMeeting, setCurrentMeeting } = useSidebar();
  const { sessions, loaded, search, download } = useIosHome();

  // Typing in Home's search field replaces the list with matching moments.
  if (search !== null && search.trim()) {
    return (
      <HomeScroll>
        <IosSearchResults query={search} />
      </HomeScroll>
    );
  }
  if (search !== null) {
    // An empty open field shows the idle line, as drawn.
    return (
      <HomeScroll>
        <IosSearchResults query="" />
      </HomeScroll>
    );
  }

  if (loaded && sessions.length === 0) {
    return (
      <HomeScroll>
        <EmptyHome download={download} onOpenDownload={() => router.push(MODEL_SETTINGS_ROUTE)} />
      </HomeScroll>
    );
  }

  const openSession = (s: TimelineSession) => {
    setCurrentMeeting({ id: s.id, title: s.title });
    sessionService.markOpened(s.id).catch(() => {});
    router.push(`/meeting-details?id=${s.id}`);
  };

  return (
    <HomeScroll>
      {download && (
        <div className="shrink-0 pt-4">
          <IosDownloadCard percent={download.percent} onOpen={() => router.push(MODEL_SETTINGS_ROUTE)} />
        </div>
      )}
      <HomeList selectedId={currentMeeting?.id ?? null} onOpen={openSession} />
    </HomeScroll>
  );
}
