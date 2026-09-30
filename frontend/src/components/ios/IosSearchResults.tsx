'use client';

import React, { useEffect, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { rowWhen } from '@/lib/timeline';
import { useIosHome } from './home/IosHomeContext';

const SEARCH_DEBOUNCE_MS = 250;

interface Moment {
  meetingId: string;
  title: string;
  startedAt: string;
  lineId: string;
  t: number | null;
  text: string;
  speaker: string | null;
  tag: string | null;
}

interface Result {
  key: string;
  meetingId: string;
  title: string;
  startedAt: string;
  /** The matching transcript line; absent when only the title matched. */
  hit?: string;
  lineId?: string;
}

/** The hit line with the first match in bold cyan. */
function Highlighted({ text, query }: { text: string; query: string }) {
  const at = query ? text.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <span className="font-semibold not-italic text-cyan">{text.slice(at, at + query.length)}</span>
      {text.slice(at + query.length)}
    </>
  );
}

/**
 * Home search results (design handoff v5): one row per match with the session's
 * title, its date and the matching line in italic serif. The query is typed in Home's
 * inline field and replaces the list while it is not empty. A row opens the session's
 * transcript at that line. Shared by the iPhone Home and the iPad/Mac sidebar.
 */
export function IosSearchResults({ query, compact = false }: { query: string; compact?: boolean }) {
  const router = useRouter();
  const { sessions } = useIosHome();
  const [moments, setMoments] = useState<Moment[]>([]);
  const [searched, setSearched] = useState(false);
  const now = useMemo(() => new Date(), []);
  const q = query.trim();

  useEffect(() => {
    if (!q) {
      setMoments([]);
      setSearched(false);
      return;
    }
    // A slower, older query must not overwrite a newer one's results.
    let current = true;
    const timer = setTimeout(async () => {
      try {
        const found = await invoke<Moment[]>('api_search_moments', {
          query: q,
          speaker: null,
          tag: null,
          from: null,
          to: null,
        });
        if (current) setMoments(found);
      } catch (e) {
        console.error('[Search] failed:', e);
        if (current) setMoments([]);
      }
      if (current) setSearched(true);
    }, SEARCH_DEBOUNCE_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [q]);

  const results = useMemo<Result[]>(() => {
    if (!q) return [];
    const needle = q.toLowerCase();
    const found: Result[] = moments.map((m) => ({
      key: `${m.meetingId}-${m.lineId}`,
      meetingId: m.meetingId,
      title: m.title,
      startedAt: m.startedAt,
      hit: m.text,
      lineId: m.lineId,
    }));
    // A session whose title matches is a result even when no line does.
    const seen = new Set(found.map((r) => r.meetingId));
    for (const s of sessions) {
      if (!seen.has(s.id) && s.title.toLowerCase().includes(needle)) {
        found.push({ key: `title-${s.id}`, meetingId: s.id, title: s.title, startedAt: s.startedAt });
      }
    }
    return found;
  }, [q, moments, sessions]);

  const open = (r: Result) => {
    const line = r.lineId ? `&tab=transcript&line=${encodeURIComponent(r.lineId)}` : '';
    router.push(`/meeting-details?id=${encodeURIComponent(r.meetingId)}${line}`);
  };

  const meetings = new Set(results.map((r) => r.meetingId)).size;
  const resultLine = q
    ? `${meetings} of ${sessions.length} meetings`
    : 'Type a phrase. Search looks for the words you say.';

  return (
    <div className="shrink-0 animate-fade">
      <div className={`font-mono text-[10.5px] uppercase tracking-[0.12em] text-dim ${compact ? 'pb-1 pt-[22px]' : 'pb-1.5 pt-7'}`}>
        {resultLine}
      </div>
      {results.map((r) => (
        <button
          key={r.key}
          type="button"
          onClick={() => open(r)}
          className={`flex w-full flex-col gap-1 border-t border-rule text-left text-fg transition-colors hover:text-cyan ${
            compact ? 'py-3' : 'py-[14px]'
          }`}
        >
          <span className="flex items-baseline gap-2.5">
            <span className={`flex-1 font-semibold leading-[1.3] ${compact ? 'text-[15px]' : 'text-[16px]'}`}>
              {r.title}
            </span>
            <span className="shrink-0 font-mono text-[10.5px] text-dim">{rowWhen(new Date(r.startedAt), now)}</span>
          </span>
          {r.hit && (
            <span
              className={`font-serif italic leading-[1.4] text-ink-muted ${compact ? 'text-[15px]' : 'text-[16px]'}`}
            >
              <Highlighted text={r.hit} query={q} />
            </span>
          )}
        </button>
      ))}
      {searched && results.length === 0 && (
        <div className="border-t border-rule py-4 font-serif text-[17px] leading-[1.5] text-ink-muted [text-wrap:pretty]">
          Nothing yet. Search looks for the words you type, in every session and every language.
        </div>
      )}
    </div>
  );
}
