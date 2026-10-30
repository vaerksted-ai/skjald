'use client';

import { useCallback, useEffect, useRef, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { useSessionAudio } from '@/components/ios/session/useSessionAudio';
import { useConfig } from '@/contexts/ConfigContext';
import { confirmAction } from '@/lib/confirmAction';
import { engineForLanguage } from '@/lib/reprocessEngine';
import { processingService, watchTranscribeRest } from '@/services/processingService';
import { Destination, SessionLine, SessionView, sessionService } from '@/services/sessionService';
import type { AskCitationTarget } from './AskBar';
import { type EditResult, type EditTarget, planCorrection } from './lineCorrection';

export type SessionTab = 'outcome' | 'transcript' | 'notes';

/** The tab a `?tab=` value names. The old Ask tab is the Outcome now: Ask lives in the bar under every tab. */
export function tabFrom(tab: string | null): SessionTab {
  return tab === 'transcript' || tab === 'notes' ? tab : 'outcome';
}

/** Send: open or not, the destination to send to on opening (⌘↩), and where the keyboard lands (⌘E). */
export interface ShareState {
  open: boolean;
  sendTo: string | null;
  focus: 'default' | 'first';
}
export const SHARE_CLOSED: ShareState = { open: false, sendTo: null, focus: 'default' };

const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

/**
 * Everything the iPhone and the iPad/Mac session screens share: the session and its
 * refresh while the outcome is being written, the tab, tags, Send, the correct-a-line
 * flow, jumping to a moment or a cited line, writing the outcome again, and deleting.
 * The screens own only their chrome.
 */
export function useSessionScreen({
  meetingId,
  initialTab,
  openSend,
  focusLineId,
}: {
  meetingId: string;
  initialTab: SessionTab;
  openSend: boolean;
  focusLineId: string | null;
}) {
  const router = useRouter();
  const { refresh: refreshHome } = useIosHome();
  const { setCurrentMeeting } = useSidebar();
  const [session, setSession] = useState<SessionView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<SessionTab>(initialTab);
  const [focusLine, setFocusLine] = useState<string | null>(focusLineId);
  const [tags, setTags] = useState<string[]>([]);
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tagOpen, setTagOpen] = useState(false);
  const [share, setShare] = useState<ShareState>(openSend ? { ...SHARE_CLOSED, open: true } : SHARE_CLOSED);
  const [editing, setEditing] = useState<EditTarget | null>(null);
  /** The line whose speaker is being named or reassigned from the Transcript. */
  const [speakerLine, setSpeakerLine] = useState<SessionLine | null>(null);
  const [renaming, setRenaming] = useState(false);
  /** Transcribing the recording again, before the outcome is written again. */
  const [reprocessing, setReprocessing] = useState<string | null>(null);
  const [reprocessOpen, setReprocessOpen] = useState(false);
  /** Whether hviske's files are on this device; asked each time the sheet opens, since it can be added in Settings meanwhile. */
  const [hviskeInstalled, setHviskeInstalled] = useState(false);
  const { selectedLanguage, transcriptModelConfig } = useConfig();

  useEffect(() => {
    if (!reprocessOpen) return;
    let cancelled = false;
    invoke<{ installed: boolean }>('hviske_status')
      .then((s) => !cancelled && setHviskeInstalled(!!s.installed))
      .catch(() => !cancelled && setHviskeInstalled(false));
    return () => {
      cancelled = true;
    };
  }, [reprocessOpen]);

  const load = useCallback(async () => {
    try {
      setSession(await sessionService.getSession(meetingId));
      setError(null);
    } catch (e) {
      setError(message(e));
    }
  }, [meetingId]);

  const loadTags = useCallback(() => {
    sessionService
      .listTags()
      .then((t) => setTags(t.map((x) => x.name)))
      .catch(() => {});
  }, []);

  useEffect(() => {
    setSession(null);
    setTab(initialTab);
    setFocusLine(focusLineId);
    // The session is what the screen waits for; the rest must not compete with it.
    load().then(() => {
      loadTags();
      sessionService.markOpened(meetingId).catch(() => {});
      sessionService
        .listDestinations()
        .then(setDestinations)
        .catch(() => {});
    });
  }, [meetingId, initialTab, focusLineId, load, loadTags]);

  const writeOutcome = useCallback(async () => {
    try {
      await sessionService.writeOutcome(meetingId);
    } catch (e) {
      toast.error(message(e));
    }
    load();
    refreshHome();
  }, [meetingId, load, refreshHome]);

  /** Opens the "Transcribe again" sheet: the language to listen for, then go. */
  const reprocess = () => {
    if (!session?.audioPath || !session.folderPath || reprocessing) return;
    setReprocessOpen(true);
  };

  /**
   * Transcribes the whole recording again in `chosen` (a language code, or auto), then writes the
   * outcome again. The new transcript replaces the lines, so corrections and speaker names are lost;
   * the sheet says so. The choice is for this run only.
   */
  const startReprocess = async (chosen: string) => {
    setReprocessOpen(false);
    if (!session?.audioPath || !session.folderPath || reprocessing) return;
    // The language picks the engine: Danish goes to hviske when it is installed, whatever the
    // Settings engine is, so one badly transcribed meeting is repaired without changing Settings.
    const engine = engineForLanguage(chosen, transcriptModelConfig.provider, hviskeInstalled);
    const toastId = `reprocess-${meetingId}`;
    const show = (text: string) => {
      setReprocessing(text);
      toast.loading(text, { id: toastId });
    };
    show('Transcribing again…');
    const stop = watchTranscribeRest(meetingId, {
      onProgress: (p) => show(p.message ?? 'Transcribing again…'),
      onComplete: async () => {
        stop();
        setReprocessing(null);
        toast.dismiss(toastId);
        await load();
        writeOutcome();
      },
      onError: (error) => {
        stop();
        setReprocessing(null);
        toast.error('The recording could not be transcribed again', { id: toastId, description: error });
      },
    });
    try {
      await processingService.retranscribe(meetingId, session.folderPath, engine.language, engine.provider);
    } catch (e) {
      stop();
      setReprocessing(null);
      toast.error('The recording could not be transcribed again', { id: toastId, description: message(e) });
    }
  };

  /**
   * Listens to the recording again for who is speaking and puts the voices on the lines. Meant for a
   * session that has none (it was transcribed again, or identifying them failed); a voice you named
   * before is recognised again.
   */
  const findSpeakers = async () => {
    if (!session?.audioPath || reprocessing) return;
    const toastId = `speakers-${meetingId}`;
    const text = 'Finding who spoke…';
    setReprocessing(text);
    toast.loading(text, { id: toastId });
    const unlisten: Array<() => void> = [];
    const finish = () => {
      unlisten.splice(0).forEach((fn) => fn());
      setReprocessing(null);
    };
    unlisten.push(
      await listen<{ meeting_id: string }>('diarization-complete', async (e) => {
        if (e.payload.meeting_id !== meetingId) return;
        finish();
        toast.success('Found who spoke', { id: toastId });
        await load();
      }),
      await listen<{ meeting_id: string; error: string }>('diarization-error', (e) => {
        if (e.payload.meeting_id !== meetingId) return;
        finish();
        toast.error('Could not tell who spoke', { id: toastId, description: e.payload.error });
      }),
    );
    try {
      await invoke('start_diarization', { meetingId });
    } catch (e) {
      finish();
      toast.error('Could not tell who spoke', { id: toastId, description: message(e) });
    }
  };

  // While the outcome is being written, pick it up when it lands.
  useEffect(() => {
    if (session?.outcome.status !== 'pending') return;
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  }, [session?.outcome.status, load]);

  // The Home list only changes when the outcome lands, not on every poll.
  const wasPending = useRef(false);
  useEffect(() => {
    const pending = session?.outcome.status === 'pending';
    if (wasPending.current && !pending) refreshHome();
    wasPending.current = pending;
  }, [session?.outcome.status, refreshHome]);

  const audio = useSessionAudio(session?.audioPath ?? null, session?.duration ?? 0);

  /** Opens a moment in the transcript and plays it. */
  const jumpTo = (t: number) => {
    setTab('transcript');
    audio.playFrom(t);
  };

  const openCitation = (citation: AskCitationTarget) => {
    if (citation.meetingId !== meetingId) {
      router.push(
        `/meeting-details?id=${encodeURIComponent(citation.meetingId)}&tab=transcript&line=${encodeURIComponent(citation.lineId)}`,
      );
      return;
    }
    setFocusLine(citation.lineId);
    jumpTo(citation.t);
  };

  const changeTab = (next: SessionTab) => {
    setFocusLine(null);
    setTab(next);
    // The player lives on the Transcript tab; do not leave it playing unseen.
    if (next !== 'transcript') audio.pause();
  };

  const openShare = (next: Omit<ShareState, 'open'> = { sendTo: null, focus: 'default' }) => {
    audio.pause();
    setShare({ open: true, ...next });
  };

  /** Closing Send: a send may have gone out, so the row's status in the list and here is read again. */
  const onShareOpenChange = (open: boolean) => {
    if (open) {
      openShare();
      return;
    }
    setShare(SHARE_CLOSED);
    load();
    refreshHome();
  };

  const pickTag = async (tag: string | null) => {
    try {
      await sessionService.setMeetingTag(meetingId, tag);
      setTagOpen(false);
      await load();
      loadTags();
      refreshHome();
    } catch (e) {
      toast.error(message(e));
    }
  };

  const saveEdit = async (target: EditTarget, result: EditResult) => {
    const original = session?.lines.find((l) => l.id === target.lineId);
    if (!session || !original) return;
    const plan = planCorrection(original, result, session.speakers);
    try {
      if (plan.renameVoice) {
        await sessionService.renameSpeaker(meetingId, plan.renameVoice.speakerId, plan.renameVoice.name);
      }
      if (plan.edit) {
        await sessionService.editLine(meetingId, original.id, plan.edit.text, plan.edit.speakerId, plan.edit.addToVocabulary);
      }
      setEditing(null);
      await load();
    } catch (e) {
      toast.error('The correction could not be saved', { description: message(e) });
    }
  };

  /**
   * Adds a recording to a meeting that has none (a transcript import, or a lost file). The
   * transcript is kept exactly as it is. The core opens the file picker; cancelling is silent.
   */
  const attachRecording = async () => {
    try {
      const info = await invoke<{ filename: string } | null>('attach_recording_command', { meetingId });
      if (!info) return;
      toast.success('Recording added', { description: info.filename });
      await load();
      refreshHome();
    } catch (e) {
      toast.error('The recording could not be added', { description: message(e) });
    }
  };

  /** Starts renaming from the menu: the title lives on the Outcome tab, so go there first. */
  const startRename = () => {
    changeTab('outcome');
    setRenaming(true);
  };

  /** Saves a new title. An empty or unchanged one is dropped; the old title stays. */
  const renameMeeting = async (next: string) => {
    setRenaming(false);
    const title = next.trim();
    if (!session || !title || title === session.title) return;
    try {
      await sessionService.renameMeeting(meetingId, title);
      await load();
      refreshHome();
    } catch (e) {
      toast.error('The title could not be saved', { description: message(e) });
    }
  };

  /** Asks first, then deletes the meeting and leaves the screen. */
  const deleteMeeting = async () => {
    const title = session?.title ?? 'this meeting';
    const ok = await confirmAction(`Delete “${title}”? The recording, the transcript and the write-up are removed from this device.`, {
      title: 'Delete this meeting',
      okLabel: 'Delete',
    });
    if (!ok) return;
    try {
      await sessionService.deleteMeeting(meetingId);
      setCurrentMeeting({ id: 'intro-call', title: '+ New Call' });
      refreshHome();
      router.replace('/');
    } catch (e) {
      toast.error('The meeting could not be deleted', { description: message(e) });
    }
  };

  return {
    session,
    error,
    tab,
    changeTab,
    focusLine,
    tags,
    destinations,
    tagOpen,
    setTagOpen,
    share,
    openShare,
    onShareOpenChange,
    editing,
    setEditing,
    speakerLine,
    setSpeakerLine,
    audio,
    load,
    refreshHome,
    writeOutcome,
    reprocess,
    findSpeakers,
    reprocessing,
    reprocessOpen,
    setReprocessOpen,
    startReprocess,
    reprocessLanguage: selectedLanguage,
    /** The engine "Transcribe again" would use for a language, for the sheet to show. */
    reprocessEngineFor: (language: string) => engineForLanguage(language, transcriptModelConfig.provider, hviskeInstalled),
    jumpTo,
    openCitation,
    pickTag,
    saveEdit,
    deleteMeeting,
    attachRecording,
    renaming,
    setRenaming,
    startRename,
    renameMeeting,
  };
}
