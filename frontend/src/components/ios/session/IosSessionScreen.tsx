'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { format } from 'date-fns';
import { ArrowRight, ArrowUp, ChevronLeft, Share, Tag as TagIcon } from 'lucide-react';
import { toast } from 'sonner';
import { Destination, SessionView, sessionService } from '@/services/sessionService';
import { sessionMeta } from '@/lib/timeline';
import { useIosHome } from '../home/IosHomeContext';
import { formatClock } from '../recording/recordingUi';
import { IosTagPicker } from './IosTagPicker';
import { IosSendSheet } from './IosSendSheet';
import { EditResult, EditTarget, IosEditLineSheet } from './IosEditLineSheet';
import { IosOutcomeTab, IosTranscriptTab } from './IosSessionTabs';
import { useSessionAudio } from './useSessionAudio';

type TabKey = 'outcome' | 'transcript';

/** "TUE 28 JULY · 14:02 · 48 MIN · DA, EN" (uppercased by style). */
function headerMeta(s: SessionView): string {
  const base = sessionMeta({ ...s, tag: null, status: null });
  return `${format(new Date(s.startedAt), 'EEE d MMMM')} · ${base}`;
}

/** Notes added after the recording ("Add a note"). */
function SessionNotes({
  title,
  notes,
  onAdd,
  onDone,
}: {
  title: string;
  notes: SessionView['extras']['notes'];
  onAdd: (text: string) => Promise<void>;
  onDone: () => void;
}) {
  const [draft, setDraft] = useState('');
  const commit = async () => {
    if (!draft.trim()) return;
    await onAdd(draft);
    setDraft('');
  };
  return (
    <div
      className="absolute inset-0 z-50 flex animate-rise flex-col bg-surface px-5 motion-reduce:animate-none"
      style={{ paddingTop: 'calc(env(safe-area-inset-top) + 18px)' }}
    >
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0 flex-1 truncate text-[17px] font-semibold tracking-[-0.015em] text-ink">{title}</div>
        <button type="button" onClick={onDone} className="min-h-11 shrink-0 text-[14.5px] font-semibold text-accent">
          Done
        </button>
      </div>
      <div className="pb-1 pt-[22px] font-mono text-eyebrow uppercase text-ink-muted">Your notes</div>
      <div className="flex flex-1 flex-col gap-0.5 overflow-auto">
        {notes.map((n, i) => (
          <div key={i} className="flex gap-3 border-t border-hairline py-[11px]">
            {n.t >= 0 && (
              <span className="shrink-0 pt-[3px] font-mono text-[11px] text-ink-muted">{formatClock(n.t)}</span>
            )}
            <span className="text-[16px] leading-[1.45] text-ink">{n.text}</span>
          </div>
        ))}
        <div className="border-t border-hairline py-4 font-serif text-[16px] leading-normal text-ink-muted">
          Type what matters. Skjald keeps your words separate from the transcript and merges both into the outcome.
        </div>
      </div>
      <div
        className="flex items-center gap-2.5 border-t border-hairline pt-3"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 14px)' }}
      >
        <div className="flex min-h-11 flex-1 items-center rounded-[13px] border-[0.5px] border-ink/[0.16] bg-white/60 px-[13px] shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commit();
            }}
            placeholder="Add a note"
            autoFocus
            className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none placeholder:text-ink-muted"
          />
        </div>
        <button
          type="button"
          onClick={commit}
          aria-label="Save note"
          className="flex h-11 w-11 items-center justify-center rounded-[13px] bg-ink text-surface active:opacity-90"
        >
          <ArrowUp className="h-[18px] w-[18px]" strokeWidth={2} />
        </button>
      </div>
    </div>
  );
}

/**
 * The iPhone Session (design handoff §7): Outcome and Transcript, the tag,
 * and "Send to <destination>". `initialTab` / `openSend` come from the route
 * (the outcome-ready notification links straight to them).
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
  const { refresh: refreshHome } = useIosHome();
  const [session, setSession] = useState<SessionView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabKey>(initialTab);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tagOpen, setTagOpen] = useState(false);
  const [sendOpen, setSendOpen] = useState(openSend);
  const [notesOpen, setNotesOpen] = useState(false);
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
    } catch (e) {
      toast.error('The correction could not be saved', {
        description: e instanceof Error ? e.message : String(e),
      });
    }
  };

  const status = session.ruleDestination ? `Sends to ${session.ruleDestination}` : 'Kept on this phone';
  const sendLabel = session.sendTarget ? `Send to ${session.sendTarget.name}` : 'Send the outcome';

  return (
    <div className="relative flex h-full w-full flex-1 flex-col bg-surface">
      <div
        className="min-h-0 flex-1 overflow-y-auto overscroll-contain"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 130px)' }}
      >
        <header
          className="sticky top-0 z-20 flex items-center gap-1.5 border-b-[0.5px] border-glass-edge bg-glass px-5 pb-3 shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)] backdrop-blur-[26px] backdrop-saturate-[1.8]"
          style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
        >
          <button
            type="button"
            onClick={goBack}
            aria-label="Back"
            className="-ml-2.5 flex h-11 w-11 items-center justify-center rounded-icon text-ink active:bg-ink/[0.06]"
          >
            <ChevronLeft className="h-5 w-5" strokeWidth={2} />
          </button>
          <div className="min-w-0 truncate font-mono text-meta uppercase tracking-[0.1em] text-ink-muted">
            {headerMeta(session)}
          </div>
        </header>

        <div className="px-6 pt-6">
          <h1 className="text-session-title leading-[1.12] text-ink">{session.title}</h1>
          <div className="mt-3 flex items-center gap-2">
            <button
              type="button"
              onClick={() => setTagOpen(true)}
              className="relative flex items-center gap-1.5 rounded-full border-[1.5px] border-hairline px-3 py-1.5 text-[14px] font-semibold text-ink after:absolute after:-inset-y-1.5 after:inset-x-0 after:content-[''] active:bg-surface-raised"
            >
              <TagIcon aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              <span>{session.tag ?? 'Tag'}</span>
            </button>
            <span className="font-mono text-meta uppercase tracking-[0.08em] text-ink-muted">{status}</span>
          </div>

          <div
            role="tablist"
            className="mt-[18px] flex gap-1 rounded-[13px] border-[0.5px] border-ink/[0.14] bg-surface-raised/90 p-[3px] shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)]"
          >
            {(['outcome', 'transcript'] as const).map((key) => (
              <button
                key={key}
                type="button"
                role="tab"
                aria-selected={tab === key}
                onClick={() => setTab(key)}
                className={`min-h-9 flex-1 rounded-icon p-2 text-[14.5px] font-semibold transition-colors ${
                  tab === key ? 'bg-surface text-ink shadow-[0_1px_2px_rgba(17,17,16,0.10)]' : 'text-ink-secondary'
                }`}
              >
                {key === 'outcome' ? 'Outcome' : 'Transcript'}
              </button>
            ))}
          </div>

          {tab === 'outcome' ? (
            <IosOutcomeTab
              session={session}
              onJumpTo={(t) => {
                setTab('transcript');
                audio.playFrom(t);
              }}
              onAddNote={() => setNotesOpen(true)}
              onWriteOutcome={async () => {
                try {
                  await sessionService.writeOutcome(meetingId);
                } catch (e) {
                  toast.error(e instanceof Error ? e.message : String(e));
                }
                load();
              }}
            />
          ) : (
            <IosTranscriptTab
              session={session}
              audio={audio}
              onEditLine={(line) =>
                setEditing({ lineId: line.id, t: line.t, speakerId: line.speakerId, text: line.text })
              }
              onOpenSpeakers={() => router.push(`/speakers?id=${encodeURIComponent(meetingId)}`)}
              focusLineId={focusLineId}
            />
          )}
        </div>
      </div>

      <div
        className="absolute inset-x-0 bottom-0 z-20 flex gap-2.5 border-t-[0.5px] border-ink/[0.14] bg-glass px-5 pt-3.5 shadow-[inset_0_0.5px_0_rgba(255,255,255,0.8)] backdrop-blur-[26px] backdrop-saturate-[1.8]"
        style={{ paddingBottom: 'calc(env(safe-area-inset-bottom) + 16px)' }}
      >
        <button
          type="button"
          onClick={() => {
            audio.pause();
            setSendOpen(true);
          }}
          className="flex h-[54px] flex-1 items-center justify-center gap-[9px] rounded-card bg-ink text-[15.5px] font-semibold text-surface shadow-[0_10px_26px_rgba(17,17,16,0.22),inset_0_1px_0_rgba(255,255,255,0.24),inset_0_-1px_0_rgba(0,0,0,0.4)] active:scale-[0.99]"
        >
          <ArrowRight aria-hidden className="h-[18px] w-[18px]" strokeWidth={2} />
          <span className="truncate">{sendLabel}</span>
        </button>
        <button
          type="button"
          onClick={() => router.push(`/export?id=${encodeURIComponent(meetingId)}`)}
          aria-label="Export this session"
          className="flex h-[54px] w-[54px] shrink-0 items-center justify-center rounded-card border-[0.5px] border-ink/[0.18] bg-white/60 text-ink shadow-[inset_0_1px_0_rgba(255,255,255,0.9)] backdrop-blur-[20px] active:bg-surface-raised/85"
        >
          <Share className="h-5 w-5" strokeWidth={1.8} />
        </button>
      </div>

      {notesOpen && (
        <SessionNotes
          title={session.title}
          notes={session.extras.notes}
          onAdd={async (text) => {
            await sessionService.addNote(meetingId, text);
            await load();
          }}
          onDone={() => setNotesOpen(false)}
        />
      )}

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
