'use client';

import React from 'react';
import { useRouter } from 'next/navigation';
import { Mic } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { sessionService } from '@/services/sessionService';
import { TimelineSession } from '@/lib/timeline';
import { IosSearchResults } from '../IosSearchResults';
import { useIosHome } from './IosHomeContext';
import { IosDownloadCard } from './IosDownloadCard';
import { DayHeader, MonthHeader, NowLine, SessionRow, UpcomingRow } from './IosTimelineRows';

/** Where the download card leads until the first-run Install page exists. */
const MODEL_SETTINGS_ROUTE = '/settings/models';

function EmptyHome() {
  const router = useRouter();
  const { download } = useIosHome();

  return (
    <div className="flex flex-1 flex-col items-center justify-center px-[26px] pb-10 pt-10 text-center animate-in fade-in duration-200">
      {download && (
        <IosDownloadCard
          percent={download.percent}
          onOpen={() => router.push(MODEL_SETTINGS_ROUTE)}
          className="mb-[34px]"
        />
      )}
      <span className="flex h-[54px] w-[54px] items-center justify-center rounded-full border-[1.5px] border-hairline text-ink-muted">
        <Mic aria-hidden className="h-[22px] w-[22px]" strokeWidth={1.8} />
      </span>
      <h2 className="mt-[22px] text-[27px] font-bold leading-[1.15] tracking-[-0.03em] text-ink">
        Record your first meeting
      </h2>
      <p className="mt-[11px] font-serif text-[17px] leading-normal text-ink-secondary">
        Put the phone on the table and press record. The first one takes about a minute to write up afterwards.
      </p>
      <button
        type="button"
        onClick={() => router.push('/import')}
        className="mt-[22px] min-h-11 rounded-full border-[1.5px] border-hairline px-[18px] py-2.5 text-[14px] font-semibold text-ink transition-colors hover:border-ink-muted hover:bg-surface active:bg-surface"
      >
        Import audio you already have
      </button>
    </div>
  );
}

/**
 * Home's own scroll area. It starts at the top of the screen so the list scrolls
 * under the glass header, padded by the header's measured height
 * (`--ios-header-h`, set by IosShell) and 150 px at the bottom for the Record pill.
 */
function HomeScroll({ children }: { children: React.ReactNode }) {
  return (
    <div
      className="flex min-h-0 flex-1 flex-col overflow-y-auto overscroll-contain px-2 pb-[150px]"
      style={{ paddingTop: 'var(--ios-header-h, 150px)' }}
    >
      {children}
    </div>
  );
}

/**
 * The iPhone Home: one timeline (design handoff §2). Replaces the v1 sessions
 * list and the separate calendar screen -- the calendar now only feeds the
 * upcoming rows above the now line.
 */
export function IosHomeTimeline() {
  const router = useRouter();
  const { currentMeeting, setCurrentMeeting, handleRecordingToggle } = useSidebar();
  const {
    items,
    sessions,
    loaded,
    ui,
    search,
    openRowId,
    setOpenRowId,
    markSwiped,
    toggleMonth,
    askDelete,
    openTag,
    openSend,
    download,
  } = useIosHome();

  // Typing in Home's search field replaces the timeline with matching moments.
  if (search?.trim()) {
    return (
      <HomeScroll>
        <IosSearchResults query={search} />
      </HomeScroll>
    );
  }

  if (loaded && sessions.length === 0) {
    return (
      <HomeScroll>
        <EmptyHome />
      </HomeScroll>
    );
  }

  const openSession = (s: TimelineSession) => {
    setOpenRowId(null);
    setCurrentMeeting({ id: s.id, title: s.title });
    sessionService.markOpened(s.id).catch(() => {});
    router.push(`/meeting-details?id=${s.id}`);
  };

  return (
    <HomeScroll>
      {/* shrink-0: rows are overflow-hidden, so as flex items they would collapse. */}
      <div className="shrink-0">
        {download && (
          <div className="px-3 pt-4">
            <IosDownloadCard percent={download.percent} onOpen={() => router.push(MODEL_SETTINGS_ROUTE)} />
          </div>
        )}
        {items.map((item) => {
          switch (item.kind) {
            case 'day':
              return <DayHeader key={item.key} label={item.label} />;
            case 'now':
              return <NowLine key={item.key} label={item.label} />;
            case 'month':
              return (
                <MonthHeader
                  key={item.key}
                  label={item.label}
                  count={item.count}
                  folded={item.folded}
                  onToggle={() => toggleMonth(item.monthKey)}
                />
              );
            case 'upcoming':
              return (
                <UpcomingRow
                  key={item.key}
                  title={item.event.title}
                  meta={item.meta}
                  // Consent comes first once the v2 recording screen lands (step 3).
                  onRecord={handleRecordingToggle}
                />
              );
            case 'session':
              return (
                <SessionRow
                  key={item.key}
                  session={item.session}
                  meta={item.meta}
                  selected={currentMeeting?.id === item.session.id}
                  isOpen={openRowId === item.session.id}
                  anyOpen={openRowId !== null}
                  setOpen={(open) => setOpenRowId(open ? item.session.id : null)}
                  onSwiped={markSwiped}
                  onOpenSession={() => openSession(item.session)}
                  onTag={() => openTag(item.session)}
                  onSend={() => openSend(item.session)}
                  onDelete={() => askDelete(item.session)}
                />
              );
          }
        })}
        {!ui.hasSwiped && sessions.length > 0 && (
          <div className="px-3 pt-[22px] text-center font-mono text-[11px] uppercase tracking-[0.1em] text-ink-muted">
            Swipe a session left · tag, send, delete
          </div>
        )}
      </div>
    </HomeScroll>
  );
}
