'use client';

import React, { useEffect, useMemo, useState } from 'react';
import { useRouter } from 'next/navigation';
import { Search, X } from 'lucide-react';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';

const SEARCH_DEBOUNCE_MS = 250;

/**
 * Full-screen search for the iPhone shell. The sidebar's meeting search has no home
 * on iOS, so the top-bar search button opens this sheet instead: titles match instantly,
 * transcript matches stream in from the same `api_search_transcripts` command.
 */
export function IosSearchSheet({ onClose }: { onClose: () => void }) {
  const router = useRouter();
  const { meetings, setCurrentMeeting, searchTranscripts, searchResults, isSearching } = useSidebar();
  const [query, setQuery] = useState('');

  const trimmed = query.trim();

  useEffect(() => {
    if (!trimmed) {
      searchTranscripts('');
      return;
    }
    const timer = setTimeout(() => searchTranscripts(trimmed), SEARCH_DEBOUNCE_MS);
    return () => clearTimeout(timer);
    // searchTranscripts is re-created every provider render; depending on it would
    // restart the debounce on every keystroke elsewhere in the app.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trimmed]);

  // Title matches first, then meetings that only matched inside their transcript.
  const results = useMemo(() => {
    if (!trimmed) return [];

    const lower = trimmed.toLowerCase();
    const titleMatches = meetings.filter((m) => m.title.toLowerCase().includes(lower));
    const titleMatchIds = new Set(titleMatches.map((m) => m.id));
    const snippetById = new Map(searchResults.map((r) => [r.id, r.matchContext]));

    const transcriptOnlyMatches = searchResults
      .filter((r) => !titleMatchIds.has(r.id))
      .map((r) => meetings.find((m) => m.id === r.id) ?? { id: r.id, title: r.title });

    return [...titleMatches, ...transcriptOnlyMatches].map((meeting) => ({
      ...meeting,
      snippet: snippetById.get(meeting.id) ?? null,
    }));
  }, [trimmed, meetings, searchResults]);

  const openMeeting = (id: string, title: string) => {
    setCurrentMeeting({ id, title });
    onClose();
    router.push(`/meeting-details?id=${id}`);
  };

  return (
    <div className="fixed inset-0 z-50 flex flex-col bg-background">
      <div
        className="flex shrink-0 items-center gap-2 border-b border-border px-5 pb-3"
        style={{ paddingTop: 'calc(env(safe-area-inset-top) + 12px)' }}
      >
        <div className="flex h-10 flex-1 items-center gap-2 rounded-xl bg-muted px-3">
          <Search className="h-4 w-4 shrink-0 text-muted-foreground" strokeWidth={1.8} />
          <input
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search sessions"
            className="min-w-0 flex-1 bg-transparent text-[16px] text-foreground outline-none placeholder:text-muted-foreground"
          />
          {query && (
            <button type="button" aria-label="Clear search" onClick={() => setQuery('')}>
              <X className="h-4 w-4 text-muted-foreground" />
            </button>
          )}
        </div>
        <button
          type="button"
          onClick={onClose}
          className="shrink-0 px-1 text-[15px] font-semibold text-accent"
        >
          Cancel
        </button>
      </div>

      <div
        className="flex-1 overflow-y-auto"
        style={{ paddingBottom: 'env(safe-area-inset-bottom)' }}
      >
        {!trimmed ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">
            Search meeting titles and transcripts.
          </p>
        ) : results.length === 0 ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">
            {isSearching ? 'Searching…' : `No sessions match "${trimmed}".`}
          </p>
        ) : (
          results.map((result) => (
            <button
              key={result.id}
              type="button"
              onClick={() => openMeeting(result.id, result.title)}
              className="block w-full border-t border-border px-5 py-4 text-left transition-colors active:bg-muted"
            >
              <div className="truncate text-[16.5px] font-semibold tracking-[-0.01em] text-foreground">
                {result.title}
              </div>
              {result.snippet && (
                <div className="mt-1.5 line-clamp-2 text-[13.5px] leading-snug text-muted-foreground">
                  {result.snippet}
                </div>
              )}
            </button>
          ))
        )}
      </div>
    </div>
  );
}
