'use client';

import React from 'react';
import { useRouter } from 'next/navigation';
import { ChevronLeft, Share } from 'lucide-react';
import { AskBar } from '@/components/session/AskBar';
import { GlassTab, GlassTabs } from '@/components/session/GlassTabs';
import { SessionMenu } from '@/components/session/SessionMenu';
import { SessionOverlays, SessionPane } from '@/components/session/SessionBody';
import { ShareSheet } from '@/components/session/ShareSheet';
import { type SessionTab, useSessionScreen } from '@/components/session/useSessionScreen';

const TABS: GlassTab<SessionTab>[] = [
  { key: 'outcome', label: 'Summary' },
  { key: 'transcript', label: 'Transcript' },
  { key: 'notes', label: 'Notes' },
];

/**
 * The iPhone Session (design handoff v5): over a scroll-edge fade, a glass back button,
 * the segmented control (Outcome, Transcript, Notes), Send (sunset) and the overflow
 * menu; the tab's pane under it; and the Ask bar at the foot. `initialTab` / `openSend`
 * come from the route (the outcome-ready notification links straight to them).
 */
export function IosSessionScreen({
  meetingId,
  initialTab = 'outcome',
  openSend = false,
  focusLineId = null,
}: {
  meetingId: string;
  initialTab?: SessionTab;
  openSend?: boolean;
  /** Search result: scroll the transcript to this line and mark it. */
  focusLineId?: string | null;
}) {
  const router = useRouter();
  const screen = useSessionScreen({
    meetingId,
    initialTab,
    openSend,
    focusLineId,
  });
  const { session } = screen;

  const goBack = () => {
    if (window.history.length > 1) router.back();
    else router.push('/');
  };

  // The header paints at once; the body follows when the session arrives.
  const writing = session?.outcome.status === 'pending';

  return (
    <div className="relative flex h-full w-full flex-1 flex-col bg-page">
      <div
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 130px)' }}
      >
        {(
          <header
            className="scroll-edge-top sticky top-0 z-20 px-3 pb-5"
            style={{ paddingTop: 'calc(env(safe-area-inset-top) + 8px)' }}
          >
            <div className="flex items-center gap-1.5">
              <button
                type="button"
                onClick={goBack}
                aria-label="Back"
                className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-cyan"
              >
                <ChevronLeft aria-hidden className="h-[19px] w-[19px]" strokeWidth={2.2} />
              </button>
              <GlassTabs
                variant="phone"
                label="Session"
                items={TABS}
                value={screen.tab}
                onValueChange={screen.changeTab}
              />
              <button
                type="button"
                onClick={() => screen.openShare()}
                aria-label="Send"
                aria-expanded={screen.share.open}
                className={`press flex h-11 w-11 shrink-0 items-center justify-center rounded-full ${screen.share.open ? 'bg-fg text-ground' : 'glass text-cyan'}`}
              >
                <Share aria-hidden className="h-4 w-4" strokeWidth={2} />
              </button>
              {session && (
                <SessionMenu
                  meetingId={meetingId}
                  folderPath={session.folderPath}
                  busy={writing || !!screen.reprocessing}
                  tag={session.tag}
                  hasRecording={!!session.audioPath}
                  onAddRecording={screen.attachRecording}
                  onWriteAgain={screen.writeOutcome}
                  onReprocess={screen.reprocess}
          linked={!!session.calendarEvent}
          onLinkCalendar={() => screen.setLinkOpen(true)}
                  onRename={screen.startRename}
                  onTag={() => screen.setTagOpen(true)}
                  onDelete={screen.deleteMeeting}
                />
              )}
            </div>
          </header>
        )}

        <div className="px-7 pt-1">
          {session ? (
            <SessionPane screen={screen} session={session} desk={false} />
          ) : screen.error ? (
            <p className="pt-16 text-center text-[0.9375rem] text-ink-muted">{screen.error}</p>
          ) : null}
        </div>
      </div>

      {<AskBar meetingId={meetingId} desk={false} onOpenCitation={screen.openCitation} />}

      <ShareSheet open={screen.share.open} meetingId={meetingId} onClose={() => screen.onShareOpenChange(false)} />
      {session && <SessionOverlays screen={screen} session={session} />}
    </div>
  );
}
