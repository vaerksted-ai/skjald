'use client';

import React, { useState } from 'react';
import { ArrowRight } from 'lucide-react';
import { toast } from 'sonner';
import type { SessionView } from '@/services/sessionService';
import { sessionService } from '@/services/sessionService';
import { cn } from '@/lib/utils';
import { formatMoment } from './sessionFormat';
import { stampClass } from './TranscriptTab';

/**
 * The Notes tab (design handoff v5): the transcript's layout, with "You" as the
 * speaker. Notes typed during the recording carry their moment; one added afterwards
 * has none. The field at the foot adds a note to the meeting.
 */
export function NotesTab({
  session,
  desk,
  onAdded,
}: {
  session: SessionView;
  desk: boolean;
  onAdded: () => void;
}) {
  const [draft, setDraft] = useState('');
  const notes = session.extras.notes;

  const add = async () => {
    const text = draft.trim();
    if (!text) return;
    try {
      await sessionService.addNote(session.id, text);
      setDraft('');
      onAdded();
    } catch (e) {
      toast.error('The note could not be saved', { description: e instanceof Error ? e.message : String(e) });
    }
  };

  return (
    <div className="animate-fade">
      <div className="font-mono text-[10.5px] uppercase tracking-[0.12em] text-dim">Notes · {session.title}</div>
      <div className="mt-4 flex flex-col">
        {notes.map((n, i) => (
          <div key={i} className="flex items-start gap-3 border-t border-rule py-3.5">
            <span className={stampClass}>{formatMoment(n.t)}</span>
            <span className="flex min-w-0 flex-1 flex-col gap-[3px]">
              <span className="text-[12.5px] font-semibold text-dim">You</span>
              <span className={cn('text-pretty leading-[1.5] text-fg', desk ? 'text-[17px]' : 'text-[16px]')}>
                {n.text}
              </span>
            </span>
          </div>
        ))}
        {notes.length === 0 && (
          <p className="border-t border-rule pt-4 font-serif text-[18px] leading-normal text-lede">
            No notes yet. Notes you type while recording show up here, with the moment you wrote them.
          </p>
        )}
      </div>
      <div className="mt-4 flex h-11 items-center gap-2 border-t border-rule pt-3">
        <input
          type="text"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) void add();
          }}
          placeholder="Add a note"
          aria-label="Add a note"
          className="min-w-0 flex-1 bg-transparent text-[16px] text-fg outline-none placeholder:text-dim"
        />
        <button
          type="button"
          onClick={() => void add()}
          disabled={!draft.trim()}
          aria-label="Save the note"
          className="press relative flex h-8 w-8 shrink-0 items-center justify-center rounded-full border-[0.5px] border-fg/20 text-cyan after:absolute after:-inset-1.5 after:content-[''] disabled:opacity-40"
        >
          <ArrowRight aria-hidden className="h-[14px] w-[14px]" strokeWidth={2.2} />
        </button>
      </div>
    </div>
  );
}
