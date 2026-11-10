'use client';

import React from 'react';
import { ChevronDown } from 'lucide-react';
import { useRouter } from 'next/navigation';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { useSidebar } from '@/components/Sidebar/SidebarProvider';
import { TimelineSession } from '@/lib/timeline';
import { formatDuration } from '@/lib/utils';
import { nextRecordingTarget, targetFromEvent } from '@/lib/reminderRecordTarget';
import { ImportProgressRow } from '@/components/ImportAudio/ImportProgressRow';
import { isWatchSource } from '@/lib/importJob';
import { HomeEmptyCards } from './HomeEmptyCards';
import { useIosHome } from './IosHomeContext';

/**
 * The Home list (design handoff v5): Today's upcoming events, then the groups. One
 * implementation for the iPhone's page and the iPad/Mac sidebar; `compact` is the
 * sidebar's slightly smaller type. Rows are flat on the ground, separated by rules.
 */
export function HomeList({
  compact = false,
  selectedId = null,
  onOpen,
}: {
  compact?: boolean;
  selectedId?: string | null;
  onOpen: (session: TimelineSession) => void;
}) {
  const { items, toggleGroup } = useIosHome();
  const { handleRecordingToggle } = useSidebar();
  // The pill starts a recording; while one runs, the same call would stop it.
  const { isRecording, isPaused, activeDuration } = useRecordingState();
  const router = useRouter();
  const rowPad = compact ? 'py-3' : 'py-[14px]';
  const title = compact ? 'text-[0.9375rem]' : 'text-[1rem]';

  return (
    <div className="shrink-0">
      <ImportProgressRow compact={compact} />
      <HomeEmptyCards />
      {isRecording && (
        // The recording in progress is not a saved session yet: it leads the list and opens the
        // recording screen.
        <button
          type="button"
          onClick={() => router.push('/')}
          className={`flex w-full items-center gap-3 border-t border-rule text-left active:opacity-55 ${rowPad} ${
            compact ? 'mt-3' : 'mt-[18px]'
          }`}
        >
          <span
            aria-hidden
            className={`h-2 w-2 shrink-0 rounded-full ${isPaused ? 'bg-warning' : 'animate-blip bg-signal'}`}
          />
          <span className={`min-w-0 flex-1 font-semibold leading-[1.3] text-fg ${title}`}>
            {isPaused ? 'Paused' : 'Recording'}
            <span className="font-mono text-[0.75rem] font-normal uppercase tracking-[0.08em] text-pink"> · live</span>
          </span>
          <span className="shrink-0 font-mono text-[0.75rem] tabular-nums text-dim">
            {formatDuration(Math.floor(activeDuration ?? 0))}
          </span>
        </button>
      )}
      {items.map((item, index) => {
        switch (item.kind) {
          case 'group': {
            // The first group sits a little lower, under the header.
            const pad = index === 0 ? (compact ? 'pt-[34px]' : 'pt-11') : compact ? 'pt-7' : 'pt-[34px]';
            const inner = (
              <>
                <span className="text-[0.75rem] uppercase tracking-[0.14em] text-dim">{item.label}</span>
                {item.count !== null && <span className="text-[0.75rem] text-dimmer">{item.count}</span>}
                {item.foldable && (
                  <ChevronDown
                    aria-hidden
                    className={`ml-auto h-3 w-3 text-dim transition-transform duration-200 motion-reduce:transition-none ${
                      item.folded ? '' : 'rotate-180'
                    }`}
                    strokeWidth={2.2}
                  />
                )}
              </>
            );
            const cls = `flex w-full items-baseline gap-2 pb-2 text-left font-mono ${pad}`;
            return item.foldable ? (
              <button
                key={item.key}
                type="button"
                onClick={() => toggleGroup(item.key)}
                aria-expanded={!item.folded}
                className={`${cls} min-h-11 active:opacity-55`}
              >
                {inner}
              </button>
            ) : (
              <div key={item.key} className={cls}>
                {inner}
              </div>
            );
          }
          case 'upcoming':
            return (
              <div key={item.key} className={`flex items-baseline gap-3 border-t border-rule ${rowPad}`}>
                <span className={`dt-wrap min-w-0 flex-1 truncate font-semibold leading-[1.3] text-fg ${title}`}>
                  {item.event.title}
                </span>
                {item.soon && !isRecording && (
                  <button
                    type="button"
                    onClick={() => {
                      // Record for this meeting: its title, its calendar link and attendees.
                      nextRecordingTarget.set(
                        targetFromEvent({
                          id: item.event.id,
                          source: item.event.source,
                          summary: item.event.title,
                          start: item.event.start.toISOString(),
                          attendees: item.event.attendees ?? [],
                        }),
                      );
                      handleRecordingToggle();
                    }}
                    // 32 px as drawn; the pseudo-element lifts the hit area to 44.
                    className={`relative flex shrink-0 items-center gap-[7px] rounded-full border-[0.5px] border-pink/55 bg-pink/10 px-3 text-[0.8125rem] font-semibold text-pink transition-[background-color,transform] duration-100 active:scale-[0.96] before:absolute before:-inset-y-2 before:inset-x-0 hover:bg-pink/20 ${
                      compact ? 'h-[30px]' : 'h-8'
                    }`}
                  >
                    <span aria-hidden className="h-[7px] w-[7px] animate-blip rounded-full bg-pink" />
                    Record
                  </button>
                )}
                <span className={`shrink-0 font-mono text-[0.75rem] text-dim ${compact ? 'uppercase tracking-[0.12em]' : ''}`}>
                  {item.time}
                </span>
              </div>
            );
          case 'session': {
            const selected = item.session.id === selectedId;
            return (
              <button
                key={item.key}
                type="button"
                onClick={() => onOpen(item.session)}
                aria-current={selected ? 'page' : undefined}
                className={`flex w-full items-baseline gap-3 border-t border-rule text-left transition-[color,opacity] duration-100 hover:text-cyan active:opacity-55 ${rowPad} ${
                  selected ? 'text-cyan' : 'text-fg'
                }`}
              >
                <span className={`dt-wrap min-w-0 flex-1 truncate font-semibold leading-[1.3] ${title}`}>
                  {item.session.title}
                </span>
                {(isWatchSource(item.session.source) || item.fromWatch) && (
                  // v5.1: the session came from the Watch. 12 px minimum (accessibility).
                  <span className="inline-block shrink-0 rounded-full border-[0.5px] border-cyan/35 px-[7px] py-[2px] align-[1px] font-mono text-[0.75rem] font-normal uppercase leading-none tracking-[0.08em] text-cyan">
                    Watch
                  </span>
                )}
                {item.unfinished && (
                  // A dot, not a word: the row stays on one line. The word is for screen readers.
                  <span aria-hidden className="h-[7px] w-[7px] shrink-0 self-center rounded-full bg-pink" />
                )}
                <span
                  className={`shrink-0 font-mono text-[0.75rem] text-dim ${compact ? 'uppercase tracking-[0.12em]' : ''}`}
                >
                  {item.when}
                </span>
                {item.unfinished && <span className="sr-only">, unfinished</span>}
              </button>
            );
          }
        }
      })}
    </div>
  );
}
