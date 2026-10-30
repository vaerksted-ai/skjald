'use client';

import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { listen } from '@tauri-apps/api/event';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import type { UpcomingCalendarEvent } from '@/services/calendarService';
import { fetchUpcomingEvents } from '@/services/calendarEvents';
import { sessionService } from '@/services/sessionService';
import { buildTimeline, TimelineItem, TimelineSession, UpcomingEvent } from '@/lib/timeline';
import {
  applySpeechModelProgress,
  currentSpeechModelDownload,
  finishSpeechModelDownload,
  SPEECH_MODEL_DOWNLOAD_EVENTS,
  SpeechModelDownload,
  SpeechModelDownloads,
  SpeechModelProgressPayload,
} from '@/lib/speechModelDownload';

/** Per-device Home UI state that survives relaunch (design handoff: `UI`). */
interface HomeUiState {
  /** Foldable groups the person has opened: a month's "yyyy-MM", or "earlier". Everything else starts folded. */
  unfolded: string[];
}

const UI_STORAGE_KEY = 'skjald.home.ui';
const DEFAULT_UI: HomeUiState = { unfolded: [] };
/** The now line and "in 1 h 38" labels tick at this rate. */
const CLOCK_MS = 30_000;

export type ModelDownload = SpeechModelDownload;

interface IosHomeContextValue {
  items: TimelineItem[];
  sessions: TimelineSession[];
  loaded: boolean;
  /** Fold or unfold a month or "Earlier" (by its group key). */
  toggleGroup: (key: string) => void;
  /** Home search: null while closed, else the field's text (the phone's inline search). */
  search: string | null;
  setSearch: (query: string | null) => void;
  download: ModelDownload | null;
  refresh: () => Promise<void>;
}

const IosHomeContext = createContext<IosHomeContextValue | null>(null);

export function useIosHome() {
  const ctx = useContext(IosHomeContext);
  if (!ctx) throw new Error('useIosHome must be used within IosHomeProvider');
  return ctx;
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
  return fetchUpcomingEvents(20);
}

export function IosHomeProvider({ children }: { children: React.ReactNode }) {
  const { meetings } = useSidebar();
  const [sessions, setSessions] = useState<TimelineSession[]>([]);
  const [calendar, setCalendar] = useState<UpcomingCalendarEvent[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [now, setNow] = useState(() => new Date());
  const [ui, setUi] = useState<HomeUiState>(DEFAULT_UI);
  const [search, setSearch] = useState<string | null>(null);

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

  // Background speech-model download, from whichever engine (never blocks Record).
  const [downloads, setDownloads] = useState<SpeechModelDownloads>({});
  useEffect(() => {
    const unlisteners = SPEECH_MODEL_DOWNLOAD_EVENTS.flatMap(({ engine, progress, complete, error, cancelled }) => [
      listen<SpeechModelProgressPayload>(progress, (e) =>
        setDownloads((d) => applySpeechModelProgress(d, engine, e.payload)),
      ),
      ...[complete, error, cancelled].filter((name): name is string => !!name).map((name) =>
        listen<{ modelName?: string }>(name, (e) =>
          setDownloads((d) => finishSpeechModelDownload(d, engine, e.payload?.modelName)),
        ),
      ),
    ]);
    return () => unlisteners.forEach((p) => p.then((fn) => fn()));
  }, []);
  const download = useMemo(() => currentSpeechModelDownload(downloads), [downloads]);

  const upcoming = useMemo<UpcomingEvent[]>(
    () =>
      calendar.map((e, i) => ({
        key: `${e.start}-${i}`,
        title: e.summary,
        start: new Date(e.start),
        end: new Date(e.end),
        id: e.id,
        source: e.source,
        attendees: e.attendees,
      })),
    [calendar],
  );

  const items = useMemo(
    () => buildTimeline({ sessions, upcoming, now, unfolded: ui.unfolded }),
    [sessions, upcoming, now, ui.unfolded],
  );

  const toggleGroup = useCallback(
    (key: string) =>
      updateUi({
        unfolded: ui.unfolded.includes(key) ? ui.unfolded.filter((k) => k !== key) : [...ui.unfolded, key],
      }),
    [ui.unfolded, updateUi],
  );

  const value = useMemo<IosHomeContextValue>(
    () => ({ items, sessions, loaded, toggleGroup, search, setSearch, download, refresh }),
    [items, sessions, loaded, toggleGroup, search, download, refresh],
  );

  return <IosHomeContext.Provider value={value}>{children}</IosHomeContext.Provider>;
}
