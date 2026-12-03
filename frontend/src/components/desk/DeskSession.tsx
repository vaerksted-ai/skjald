'use client';

import React from 'react';
import { Copy } from 'lucide-react';
import { AskBar } from '@/components/session/AskBar';
import { GlassTab, GlassTabs } from '@/components/session/GlassTabs';
import { SessionMenu } from '@/components/session/SessionMenu';
import { SessionOverlays, SessionPane } from '@/components/session/SessionBody';
import { SharePopover } from '@/components/session/SharePopover';
import { sendToast } from '@/components/session/sendToast';
import { COPY_TOAST } from '@/components/session/shareState';
import { copyOutcome } from '@/components/session/useShare';
import { type SessionTab, useSessionScreen } from '@/components/session/useSessionScreen';
import { DESK_EVENTS, useDeskEvent, useDeskKind } from './deskUi';

const TABS: GlassTab<SessionTab>[] = [
  { key: 'outcome', label: 'Summary' },
  { key: 'transcript', label: 'Transcript' },
  { key: 'notes', label: 'Notes' },
];

/**
 * The iPad/Mac Session (design handoff v5): a transparent header over the reading column
 * with the segmented control (Outcome | Transcript | Notes) at the left, Send (sunset) and
 * the overflow menu at the right; a 44 px title with Decided beside To do; and the Ask bar
 * at the foot of the pane.
 */
export function DeskSession({
  meetingId,
  initialTab = 'outcome',
  openSend = false,
  focusLineId = null,
}: {
  meetingId: string;
  initialTab?: SessionTab;
  openSend?: boolean;
  focusLineId?: string | null;
}) {
  const mac = useDeskKind() === 'mac';
  const screen = useSessionScreen({ meetingId, initialTab, openSend, focusLineId });
  const { session, audio, tab } = screen;

  useDeskEvent(DESK_EVENTS.exportSession, () => screen.openShare({ sendTo: null, focus: 'first' }));
  useDeskEvent(DESK_EVENTS.tagSession, () => screen.setTagOpen(true));
  useDeskEvent(DESK_EVENTS.share, () => screen.openShare());
  useDeskEvent(DESK_EVENTS.sendDefault, () =>
    screen.openShare({ sendTo: session?.sendTarget?.id ?? null, focus: 'default' }),
  );
  // Space: plays or pauses the transcript's player; also stops audio left playing.
  useDeskEvent(DESK_EVENTS.playPause, (e) => {
    if (!audio.available || (tab !== 'transcript' && !audio.playing)) return;
    e.preventDefault();
    audio.toggle();
  });

  if (!session) {
    return (
      <div className="flex flex-1 items-center justify-center px-8 text-center text-[0.9375rem] text-ink-muted">
        {screen.error ?? ''}
      </div>
    );
  }

  return (
    <div className="relative flex min-h-0 flex-1 flex-col bg-page">
      <div className="scroll-edge-top absolute inset-x-0 top-0 z-30 flex h-[74px] items-center gap-2.5 px-10">
        <GlassTabs variant="desk" label="Session" items={TABS} value={tab} onValueChange={screen.changeTab} />
        <span className="flex-1" />
        {tab === 'outcome' && (
          <button
            type="button"
            title="Copy the summary"
            aria-label="Copy the summary"
            onClick={() =>
              copyOutcome(meetingId)
                .then(() => sendToast(COPY_TOAST))
                .catch(() => sendToast('Could not copy', 'problem'))
            }
            className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-fg"
          >
            <Copy aria-hidden className="h-[17px] w-[17px]" strokeWidth={2} />
          </button>
        )}
        <SharePopover
          meetingId={meetingId}
          open={screen.share.open}
          onOpenChange={screen.onShareOpenChange}
          sendTo={screen.share.sendTo}
          focus={screen.share.focus}
        >
          <button
            type="button"
            title={mac ? 'Send (⇧⌘S)' : 'Send'}
            className="press min-h-11 py-2 rounded-full bg-sunset px-[22px] text-[0.875rem] font-semibold text-on-sunset shadow-pill"
          >
            Send
          </button>
        </SharePopover>
        <SessionMenu
          meetingId={meetingId}
          folderPath={session.folderPath}
          busy={session.outcome.status === 'pending' || !!screen.reprocessing}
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
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="flex justify-center px-10 pb-[150px] pt-[104px]">
          <div className="min-w-0 max-w-[720px] flex-1">
            <SessionPane screen={screen} session={session} desk />
          </div>
        </div>
      </div>

      <AskBar meetingId={meetingId} desk onOpenCitation={screen.openCitation} />
      <SessionOverlays screen={screen} session={session} />
    </div>
  );
}
