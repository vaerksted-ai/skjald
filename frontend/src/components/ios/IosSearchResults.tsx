'use client';

import React, { useEffect, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { addMonths, format, isSameWeek, startOfMonth } from 'date-fns';
import { User } from 'lucide-react';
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
      } ${on ? 'border-ink bg-ink text-paper' : 'border-hairline text-ink-secondary'}`}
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
 * Home search results (design handoff §14): every transcript line that matches,
 * across sessions, filtered by date, person and tag. The query is typed in Home's
 * header field and replaces the timeline while it is not empty. Results are
 * moments - tapping one opens the session's transcript at that line.
 */
export function IosSearchResults({ query }: { query: string }) {
  const router = useRouter();
  const { sessions, tags } = useIosHome();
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
    <div className="shrink-0 animate-fade">
      <div className="no-scrollbar flex gap-[7px] overflow-x-auto px-2 pb-1 pt-3.5">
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
        <div className="no-scrollbar flex gap-[7px] overflow-x-auto px-2 pb-2 pt-1.5">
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

      {searched && <div className="px-2 pb-2 pt-3.5 font-mono text-eyebrow uppercase text-ink-muted">{summary}</div>}
      {results.map((m) => {
        const start = new Date(m.startedAt);
        const when = isSameWeek(start, now, { weekStartsOn: 1 }) ? '' : ` · ${format(start, 'd MMMM')}`;
        return (
          <button
            key={`${m.meetingId}-${m.lineId}`}
            type="button"
            onClick={() => open(m)}
            className="block w-full border-t border-hairline px-2 py-[15px] text-left active:bg-surface"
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
        <div className="border-t border-hairline px-2 py-[18px] font-serif text-[16px] leading-normal text-ink-muted">
          {count === 0
            ? 'Nothing matches. Search looks for the words you type, in every session and every language.'
            : 'Every line that contains your words, newest session first.'}
        </div>
      )}
    </div>
  );
}
