'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { ChevronDown, ChevronLeft, PanelRight, Share } from 'lucide-react';
import { toast } from 'sonner';
import { Destination, SessionView, sessionService } from '@/services/sessionService';
import { GlassTabs } from '@/components/session/GlassTabs';
import { SessionAsk, type AskCitationTarget } from '@/components/session/SessionAsk';
import { SessionDetailsCards, SessionDetailsHeader, useSessionDetails } from '@/components/session/SessionDetails';
import { SessionFacts } from '@/components/session/SessionFacts';
import { useIosHome } from '../home/IosHomeContext';
import { IosTagPicker } from './IosTagPicker';
import { IosSendSheet } from './IosSendSheet';
import { EditResult, EditTarget, IosEditLineSheet } from './IosEditLineSheet';
import { IosOutcomeTab, IosTranscriptTab } from './IosSessionTabs';
import { useSessionAudio } from './useSessionAudio';

type TabKey = 'outcome' | 'transcript' | 'ask';

const TABS: { key: TabKey; label: string }[] = [
  { key: 'outcome', label: 'Outcome' },
  { key: 'transcript', label: 'Transcript' },
  { key: 'ask', label: 'Ask' },
];

/**
 * The iPhone Session (design handoff v4): a back button and the tag over a
 * scroll-edge fade, the glass tabs (Outcome, Transcript, Ask) under it, and a
 * floating glass capsule with Share and Details. Share opens the send sheet;
 * Details is a bottom sheet with the session's facts. `initialTab` /
 * `openSend` come from the route (the outcome-ready notification links
 * straight to them).
 */
export function IosSessionScreen({
  meetingId,
  initialTab = 'outcome',
  openSend = false,
  focusLineId = null,
}: {
  meetingId: string;
  initialTab?: TabKey;
  openSend?: boolean;
  /** Search result: scroll the transcript to this line and mark it. */
  focusLineId?: string | null;
}) {
  const router = useRouter();
  const { refresh: refreshHome, sessions: keptSessions } = useIosHome();
  const details = useSessionDetails(meetingId);
  const [session, setSession] = useState<SessionView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabKey>(initialTab);
  const [focusLine, setFocusLine] = useState<string | null>(focusLineId);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tagOpen, setTagOpen] = useState(false);
  const [sendOpen, setSendOpen] = useState(openSend);
  const [detailsOpen, setDetailsOpen] = useState(false);
  const [askFocused, setAskFocused] = useState(false);
  const [editing, setEditing] = useState<EditTarget | null>(null);

  const load = useCallback(async () => {
    try {
      setSession(await sessionService.getSession(meetingId));
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, [meetingId]);

  useEffect(() => {
    load();
    sessionService.markOpened(meetingId).catch(() => {});
    sessionService
      .listTags()
      .then((t) => setTags(t.map((x) => x.name)))
      .catch(() => {});
    sessionService
      .listDestinations()
      .then(setDestinations)
      .catch(() => {});
  }, [meetingId, load]);

  // While the outcome is being written, pick it up when it lands.
  useEffect(() => {
    if (session?.outcome.status !== 'pending') return;
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  }, [session?.outcome.status, load]);

  // A field that lost its tab never blurs; forget it so the capsule comes back.
  useEffect(() => {
    if (tab !== 'ask') setAskFocused(false);
  }, [tab]);

  const audio = useSessionAudio(session?.audioPath ?? null, session?.duration ?? 0);

  const goBack = () => {
    if (window.history.length > 1) router.back();
    else router.push('/');
  };

  if (!session) {
    return (
      <div className="flex h-full w-full flex-1 items-center justify-center px-8 text-center text-[15px] text-ink-muted">
        {error ?? ''}
      </div>
    );
  }

  const pickTag = async (tag: string | null) => {
    try {
      await sessionService.setMeetingTag(meetingId, tag);
      setTagOpen(false);
      await load();
      details.reload();
      sessionService
        .listTags()
        .then((t) => setTags(t.map((x) => x.name)))
        .catch(() => {});
      refreshHome();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  const saveEdit = async (target: EditTarget, result: EditResult) => {
    const original = session.lines.find((l) => l.id === target.lineId);
    if (!original) return;
    const textChanged = result.text.trim() !== original.text.trim() && result.text.trim() !== '';
    const speakerChanged = result.speakerId !== null && result.speakerId !== original.speakerId;
    try {
      if (speakerChanged && result.everyLineFromVoice && original.speakerId) {
        const name = session.speakers.find((s) => s.id === result.speakerId)?.name;
        if (name) await sessionService.renameSpeaker(meetingId, original.speakerId, name);
        if (textChanged) await sessionService.editLine(meetingId, original.id, result.text, null);
      } else if (speakerChanged || textChanged) {
        await sessionService.editLine(
          meetingId,
          original.id,
          textChanged ? result.text : null,
          speakerChanged ? result.speakerId : null,
        );
      }
      setEditing(null);
      await load();
      details.reload();
    } catch (e) {
      toast.error('The correction could not be saved', {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  };

  // Notes and voice names are edited inside the sheet; the Outcome's "What you typed"
  // and the transcript's speaker names read this screen's own copy, so refresh it.
  const setDetails = (open: boolean) => {
    setDetailsOpen(open);
    if (!open) load();
  };

  /** Opens a moment in the transcript and plays it. */
  const jumpTo = (t: number) => {
    if (detailsOpen) setDetails(false);
    setTab('transcript');
    audio.playFrom(t);
  };

  const openCitation = (citation: AskCitationTarget) => {
    if (citation.meetingId === meetingId) {
      setFocusLine(citation.lineId);
      setTab('transcript');
    } else {
      router.push(
        `/meeting-details?id=${encodeURIComponent(citation.meetingId)}&tab=transcript&line=${encodeURIComponent(citation.lineId)}`,
      );
    }
  };

  const capsuleHidden = tab === 'ask' && askFocused;

  return (
    <div className="relative flex h-full w-full flex-1 flex-col bg-paper">
      <div
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 130px)' }}
      >
        <header
          className="scroll-edge-top sticky top-0 z-20 px-4 pb-5"
          style={{ paddingTop: 'calc(env(safe-area-inset-top) + 8px)' }}
        >
          <div className="flex items-center gap-2.5">
            <button
              type="button"
              onClick={goBack}
              aria-label="Back"
              className="glass press flex h-11 w-11 shrink-0 items-center justify-center text-ink"
            >
              <ChevronLeft aria-hidden className="h-[19px] w-[19px]" strokeWidth={1.9} />
            </button>
            <button
              type="button"
              onClick={() => setTagOpen(true)}
              aria-label={session.tag ? `Tag: ${session.tag}. Change` : 'Tag this session'}
              className="press flex min-h-11 min-w-0 items-center gap-1.5 text-left text-[16px] font-semibold tracking-[-0.015em] text-ink"
            >
              <span className="truncate">{session.tag ?? 'Session'}</span>
              <ChevronDown aria-hidden className="h-3.5 w-3.5 shrink-0 text-ink-muted" strokeWidth={2} />
            </button>
          </div>
          <div className="mt-2.5">
            <GlassTabs
              variant="phone"
              label="Session"
              items={TABS}
              value={tab}
              onValueChange={(next) => {
                setFocusLine(null);
                setTab(next);
              }}
            />
          </div>
        </header>

        <div className="px-5 pt-1">
          {tab === 'outcome' && (
            <>
              <h1 className="text-pretty text-session-title-phone text-ink">{session.title}</h1>
              <SessionFacts {...details.facts} onOpenDetails={() => setDetails(true)} />
              <IosOutcomeTab
                session={session}
                onJumpTo={jumpTo}
                onAddNote={() => setDetails(true)}
                onWriteOutcome={async () => {
                  try {
                    await sessionService.writeOutcome(meetingId);
                  } catch (e) {
                    toast.error(e instanceof Error ? e.message : String(e));
                  }
                  load();
                }}
              />
            </>
          )}
          {tab === 'transcript' && (
            <IosTranscriptTab
              session={session}
              audio={audio}
              onEditLine={(line) =>
                setEditing({ lineId: line.id, t: line.t, speakerId: line.speakerId, text: line.text })
              }
              onOpenSpeakers={() => router.push(`/speakers?id=${encodeURIComponent(meetingId)}`)}
              focusLineId={focusLine}
            />
          )}
          {tab === 'ask' && (
            <div
              onFocus={(e) => setAskFocused(e.target instanceof HTMLInputElement)}
              onBlur={() => setAskFocused(false)}
            >
              <SessionAsk
                variant="phone"
                meetingId={meetingId}
                sessionCount={Math.max(keptSessions.length, 1)}
                allScopeAvailable
                onOpenCitation={openCitation}
              />
            </div>
          )}
        </div>
      </div>

      {/* Hidden while the Ask field has the keyboard: the capsule would sit on top of it. */}
      {!capsuleHidden && (
        <div
          className="glass absolute inset-x-3.5 z-30 flex gap-1.5 p-[5px]"
          style={{ bottom: 'calc(env(safe-area-inset-bottom) + 28px)' }}
        >
          <button
            type="button"
            onClick={() => {
              audio.pause();
              setSendOpen(true);
            }}
            className="press flex h-12 flex-1 items-center justify-center gap-[9px] rounded-full bg-ink text-[15.5px] font-semibold text-paper hover:bg-ink-hover"
          >
            <Share aria-hidden className="h-4 w-4" strokeWidth={2} />
            <span>Share</span>
          </button>
          <button
            type="button"
            onClick={() => setDetails(true)}
            aria-label="Details"
            className="press flex h-12 w-12 shrink-0 items-center justify-center rounded-full text-ink active:bg-surface/90"
          >
            <PanelRight aria-hidden className="h-[17px] w-[17px]" strokeWidth={1.9} />
          </button>
        </div>
      )}

      <DialogPrimitive.Root open={detailsOpen} onOpenChange={setDetails}>
        <DialogPrimitive.Portal>
          <DialogPrimitive.Overlay className="fixed inset-0 z-50 animate-fade bg-scrim" />
          <DialogPrimitive.Content
            aria-describedby={undefined}
            className="fixed inset-x-0 bottom-0 top-[110px] z-50 flex animate-rise flex-col overflow-y-auto rounded-t-sheet bg-glass-sheet pt-4 shadow-sheet outline-none backdrop-blur-[30px] backdrop-saturate-[1.8]"
          >
            <DialogPrimitive.Title className="sr-only">Session details</DialogPrimitive.Title>
            <div className="px-4 pb-3">
              <SessionDetailsHeader onClose={() => setDetails(false)} />
            </div>
            <div
              className="flex flex-col gap-3 px-4"
              style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 32px)' }}
            >
              <SessionDetailsCards details={details} onJumpTo={jumpTo} />
            </div>
          </DialogPrimitive.Content>
        </DialogPrimitive.Portal>
      </DialogPrimitive.Root>

      <IosTagPicker
        open={tagOpen}
        sessionTitle={session.title}
        currentTag={session.tag}
        tags={tags}
        destinations={destinations.map((d) => ({ name: d.name, autoTag: d.auto_tag }))}
        onPick={pickTag}
        onClose={() => setTagOpen(false)}
      />
      <IosSendSheet
        open={sendOpen}
        meetingId={meetingId}
        tag={session.tag}
        onClose={() => {
          setSendOpen(false);
          load();
        }}
        onDone={() => {
          setSendOpen(false);
          refreshHome();
          router.push('/');
        }}
        onShareFile={() => {
          setSendOpen(false);
          router.push(`/export?id=${encodeURIComponent(meetingId)}`);
        }}
      />
      <IosEditLineSheet
        target={editing}
        speakers={session.speakers}
        onHear={() => editing?.t != null && audio.playFrom(editing.t)}
        onCancel={() => setEditing(null)}
        onSave={(result) => editing && saveEdit(editing, result)}
      />
    </div>
  );
}
