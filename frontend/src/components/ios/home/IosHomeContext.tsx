'use client';

import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useRouter } from 'next/navigation';
import { toast } from 'sonner';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { calendarService, UpcomingCalendarEvent } from '@/services/calendarService';
import { microsoftCalendarService } from '@/services/microsoftCalendarService';
import { sessionService } from '@/services/sessionService';
import { buildTimeline, TimelineItem, TimelineSession, UpcomingEvent } from '@/lib/timeline';

/** Per-device Home UI state that survives relaunch (design handoff: `UI`). */
interface HomeUiState {
  /** Foldable groups the person has opened: a month's "yyyy-MM", or "earlier". Everything else starts folded. */
  unfolded: string[];
}

const UI_STORAGE_KEY = 'skjald.home.ui';
const DEFAULT_UI: HomeUiState = { unfolded: [] };
/** The now line and "in 1 h 38" labels tick at this rate. */
const CLOCK_MS = 30_000;

type HomeSheet =
  | { kind: 'delete'; session: TimelineSession }
  | { kind: 'send'; session: TimelineSession }
  | null;

export interface ModelDownload {
  percent: number;
}

interface IosHomeContextValue {
  items: TimelineItem[];
  sessions: TimelineSession[];
  loaded: boolean;
  /** Fold or unfold a month or "Earlier" (by its group key). */
  toggleGroup: (key: string) => void;
  /** Home search: null while closed, else the field's text (the phone's inline search). */
  search: string | null;
  setSearch: (query: string | null) => void;
  sheet: HomeSheet;
  /** Session-level actions for the outcome screen; Home rows have none. */
  askDelete: (session: TimelineSession) => void;
  openSend: (session: TimelineSession) => void;
  closeSheet: () => void;
  confirmDelete: () => Promise<void>;
  download: ModelDownload | null;
  refresh: () => Promise<void>;
}

const IosHomeContext = createContext<IosHomeContextValue | null>(null);

export function useIosHome() {
  const ctx = useContext(IosHomeContext);
  if (!ctx) throw new Error('useIosHome must be used within IosHomeProvider');
  return ctx;
}

/** Sheets hide the floating Record pill; the shell needs to know without owning them. */
export function useIosHomeSheetOpen(): boolean {
  return useContext(IosHomeContext)?.sheet != null;
}

function loadUi(): HomeUiState {
  try {
    const raw = localStorage.getItem(UI_STORAGE_KEY);
    return raw ? { ...DEFAULT_UI, ...JSON.parse(raw) } : DEFAULT_UI;
  } catch {
    return DEFAULT_UI;
  }
}

async function fetchUpcoming(): Promise<UpcomingCalendarEvent[]> {
  const settled = await Promise.allSettled([
    calendarService.getUpcomingEvents(20),
    microsoftCalendarService.getUpcomingEvents(20),
  ]);
  return settled.flatMap((r) => (r.status === 'fulfilled' && Array.isArray(r.value) ? r.value : []));
}

export function IosHomeProvider({ children }: { children: React.ReactNode }) {
  const { meetings, currentMeeting, setCurrentMeeting } = useSidebar();
  const router = useRouter();
  const [sessions, setSessions] = useState<TimelineSession[]>([]);
  const [calendar, setCalendar] = useState<UpcomingCalendarEvent[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [now, setNow] = useState(() => new Date());
  const [ui, setUi] = useState<HomeUiState>(DEFAULT_UI);
  const [sheet, setSheet] = useState<HomeSheet>(null);
  const [search, setSearch] = useState<string | null>(null);
  const [download, setDownload] = useState<ModelDownload | null>(null);

  useEffect(() => setUi(loadUi()), []);
  const updateUi = useCallback((patch: Partial<HomeUiState>) => {
    setUi((prev) => {
      const next = { ...prev, ...patch };
      try {
        localStorage.setItem(UI_STORAGE_KEY, JSON.stringify(next));
      } catch {
        // Storage unavailable: the state still applies for this session.
      }
      return next;
    });
  }, []);

  const refresh = useCallback(async () => {
    try {
      setSessions(await sessionService.getTimeline());
    } catch (error) {
      console.error('[IosHome] Failed to load sessions:', error);
    } finally {
      setLoaded(true);
    }
  }, []);

  const refreshCalendar = useCallback(async () => {
    setCalendar(await fetchUpcoming());
  }, []);

  // The sidebar provider refetches its meeting list whenever a recording is
  // saved, renamed or deleted; follow it rather than duplicating those hooks.
  useEffect(() => {
    refresh();
  }, [refresh, meetings]);

  useEffect(() => {
    refreshCalendar();
    const onVisible = () => {
      if (document.visibilityState === 'visible') {
        setNow(new Date());
        refresh();
        refreshCalendar();
      }
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, [refresh, refreshCalendar]);

  // Clock for the now line; while something is still being written, also pick
  // up its status change.
  const writingRef = useRef(false);
  writingRef.current = sessions.some((s) => s.status === 'writing');
  useEffect(() => {
    const timer = setInterval(() => {
      setNow(new Date());
      if (writingRef.current) refresh();
    }, CLOCK_MS);
    return () => clearInterval(timer);
  }, [refresh]);

  // Background speech-model download (never blocks Record).
  useEffect(() => {
    const unlisteners = [
      listen<{ progress: number; status?: string }>('parakeet-model-download-progress', (e) => {
        const { progress, status } = e.payload;
        if (status === 'completed' || status === 'cancelled' || progress >= 100) setDownload(null);
        else setDownload({ percent: Math.max(0, Math.min(99, Math.round(progress))) });
      }),
      listen('parakeet-model-download-complete', () => setDownload(null)),
      listen('parakeet-model-download-error', () => setDownload(null)),
    ];
    return () => unlisteners.forEach((p) => p.then((fn) => fn()));
  }, []);

  const upcoming = useMemo<UpcomingEvent[]>(
    () => calendar.map((e, i) => ({ key: `${e.start}-${i}`, title: e.summary, start: new Date(e.start) })),
    [calendar],
  );

  const items = useMemo(
    () => buildTimeline({ sessions, upcoming, now, unfolded: ui.unfolded }),
    [sessions, upcoming, now, ui.unfolded],
  );

  const confirmDelete = useCallback(async () => {
    if (sheet?.kind !== 'delete') return;
    const { session } = sheet;
    setSheet(null);
    setSessions((prev) => prev.filter((s) => s.id !== session.id));
    try {
      await sessionService.deleteMeeting(session.id);
      if (currentMeeting?.id === session.id) setCurrentMeeting({ id: 'intro-call', title: '+ New Call' });
      // On iPad/Mac the deleted session may be the one open beside the sidebar.
      const open =
        window.location.pathname.startsWith('/meeting-details') &&
        new URLSearchParams(window.location.search).get('id') === session.id;
      if (open) router.replace('/');
    } catch (error) {
      toast.error('The session could not be deleted', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      refresh();
    }
  }, [sheet, currentMeeting, setCurrentMeeting, refresh, router]);

  const value: IosHomeContextValue = {
    items,
    sessions,
    loaded,
    toggleGroup: (key) =>
      updateUi({
        unfolded: ui.unfolded.includes(key) ? ui.unfolded.filter((k) => k !== key) : [...ui.unfolded, key],
      }),
    search,
    setSearch,
    sheet,
    askDelete: (session) => setSheet({ kind: 'delete', session }),
    openSend: (session) => setSheet({ kind: 'send', session }),
    closeSheet: () => setSheet(null),
    confirmDelete,
    download,
    refresh,
  };

  return <IosHomeContext.Provider value={value}>{children}</IosHomeContext.Provider>;
}
