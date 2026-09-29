'use client';

import React, { useEffect, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { addMonths, format, isSameWeek, startOfMonth } from 'date-fns';
import { Search, User } from 'lucide-react';
import { useIosHome } from './home/IosHomeContext';
import { formatClock } from './recording/recordingUi';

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

interface DateRange {
  key: string;
  label: string;
  from: Date;
  to: Date;
}

/** "This month", then the earlier months that have sessions (at most four). */
function dateRanges(sessionStarts: string[], now: Date): DateRange[] {
  const thisMonth = startOfMonth(now);
  const ranges: DateRange[] = [{ key: 'this', label: 'This month', from: thisMonth, to: addMonths(thisMonth, 1) }];
  const months = Array.from(
    new Set(
      sessionStarts
        .map((s) => startOfMonth(new Date(s)))
        .filter((m) => m < thisMonth)
        .map((m) => m.getTime()),
    ),
  )
    .sort((a, b) => b - a)
    .slice(0, 4);
  for (const t of months) {
    const from = new Date(t);
    ranges.push({
      key: String(t),
      label: from.getFullYear() === now.getFullYear() ? format(from, 'MMMM') : format(from, 'MMMM yyyy'),
      from,
      to: addMonths(from, 1),
    });
  }
  return ranges;
}

function Chip({
  label,
  on,
  onClick,
  icon,
}: {
  label: string;
  on: boolean;
  onClick: () => void;
  icon?: React.ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={`relative flex shrink-0 items-center gap-[7px] rounded-full border-[1.5px] py-[7px] text-[13px] font-semibold after:absolute after:-inset-y-1.5 after:inset-x-0 after:content-[''] ${
        icon ? 'pl-[9px] pr-[13px]' : 'px-[13px]'
      } ${on ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-secondary'}`}
    >
      {icon}
      <span>{label}</span>
    </button>
  );
}

/** The moment's text with the first match highlighted. */
function Highlighted({ text, query }: { text: string; query: string }) {
  const at = query ? text.toLowerCase().indexOf(query.toLowerCase()) : -1;
  if (at < 0) return <>{text}</>;
  return (
    <>
      {text.slice(0, at)}
      <span className="bg-accent/[0.12] font-semibold text-accent">{text.slice(at, at + query.length)}</span>
      {text.slice(at + query.length)}
    </>
  );
}

/**
 * Search (design handoff §14): every transcript line that matches, across
 * sessions, filtered by date, person and tag. Results are moments - tapping
 * one opens the session's transcript at that line.
 */
export function IosSearchSheet({ onClose }: { onClose: () => void }) {
  const router = useRouter();
  const { sessions, tags } = useIosHome();
  const [query, setQuery] = useState('');
  const [range, setRange] = useState<DateRange | null>(null);
  const [person, setPerson] = useState<string | null>(null);
  const [tag, setTag] = useState<string | null>(null);
  const [people, setPeople] = useState<string[]>([]);
  const [results, setResults] = useState<Moment[]>([]);
  const [searched, setSearched] = useState(false);

  const now = useMemo(() => new Date(), []);
  const ranges = useMemo(
    () =>
      dateRanges(
        sessions.map((s) => s.startedAt),
        now,
      ),
    [sessions, now],
  );

  useEffect(() => {
    invoke<{ name: string; named: boolean }[]>('api_list_voices')
      .then((voices) => setPeople(voices.filter((v) => v.named).map((v) => v.name)))
      .catch(() => {});
  }, []);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setResults([]);
      setSearched(false);
      return;
    }
    // A slower, older query must not overwrite a newer one's results.
    let current = true;
    const timer = setTimeout(async () => {
      try {
        const found = await invoke<Moment[]>('api_search_moments', {
            query: q,
            speaker: person,
            tag,
            from: range?.from.toISOString() ?? null,
            to: range?.to.toISOString() ?? null,
          });
        if (current) setResults(found);
      } catch (e) {
        console.error('[Search] failed:', e);
        if (current) setResults([]);
      }
      if (current) setSearched(true);
    }, SEARCH_DEBOUNCE_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [query, person, tag, range]);

  const open = (m: Moment) => {
    onClose();
    router.push(
      `/meeting-details?id=${encodeURIComponent(m.meetingId)}&tab=transcript&line=${encodeURIComponent(m.lineId)}`,
    );
  };

  const count = results.length;
  const summary =
    count === 0
      ? 'No moments match'
      : `${count} ${count === 1 ? 'moment' : 'moments'}${person ? ` · said by ${person}` : ''}${
          range ? ` · ${range.key === 'this' ? 'this month' : range.label}` : ' · all time'
        }`;

  return (
    <div className="fixed inset-0 z-50 flex animate-rise flex-col bg-surface motion-reduce:animate-none">
      <div
        className="flex items-center gap-2.5 border-b-[0.5px] border-glass-edge bg-glass px-5 pb-3.5 backdrop-blur-[26px] backdrop-saturate-[1.8]"
        style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
      >
        <div className="flex h-[42px] flex-1 items-center gap-[9px] rounded-[13px] border-[0.5px] border-ink/[0.16] bg-white/55 px-[13px] shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
          <Search aria-hidden className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={2} />
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search every session"
            aria-label="Search every session"
            autoFocus
            className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none placeholder:text-ink-muted"
          />
        </div>
        <button type="button" onClick={onClose} className="min-h-11 text-[15px] font-semibold text-accent">
          Cancel
        </button>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain">
        <div className="no-scrollbar flex gap-[7px] overflow-x-auto px-5 pb-1 pt-3.5">
          {ranges.map((r) => (
            <Chip
              key={r.key}
              label={r.label}
              on={range?.key === r.key}
              onClick={() => setRange(range?.key === r.key ? null : r)}
            />
          ))}
          {tags.map((t) => (
            <Chip
              key={t.name}
              label={t.name}
              on={tag === t.name}
              onClick={() => setTag(tag === t.name ? null : t.name)}
            />
          ))}
        </div>
        {people.length > 0 && (
          <div className="no-scrollbar flex gap-[7px] overflow-x-auto px-5 pb-2 pt-1.5">
            {people.map((name) => (
              <Chip
                key={name}
                label={name}
                on={person === name}
                onClick={() => setPerson(person === name ? null : name)}
                icon={<User aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />}
              />
            ))}
          </div>
        )}

        {searched && <div className="px-5 pb-2 pt-3.5 font-mono text-eyebrow uppercase text-ink-muted">{summary}</div>}
        {results.map((m) => {
          const start = new Date(m.startedAt);
          const when = isSameWeek(start, now, { weekStartsOn: 1 }) ? '' : ` · ${format(start, 'd MMMM')}`;
          return (
            <button
              key={`${m.meetingId}-${m.lineId}`}
              type="button"
              onClick={() => open(m)}
              className="block w-full border-t border-hairline px-5 py-[15px] text-left active:bg-surface-raised"
            >
              <div className="text-[15.5px] leading-[1.45] text-ink">
                “<Highlighted text={m.text} query={query.trim()} />”
              </div>
              <div className="mt-1.5 font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">
                {m.title}
                {when}
                {m.t !== null ? ` · ${formatClock(m.t)}` : ''}
              </div>
            </button>
          );
        })}
        {searched && (
          <div className="border-t border-hairline px-5 py-[18px] font-serif text-[16px] leading-normal text-ink-muted">
            {count === 0
              ? 'Nothing matches. Search looks for the words you type, in every session and every language.'
              : 'Every line that contains your words, newest session first.'}
          </div>
        )}
      </div>
    </div>
  );
}
