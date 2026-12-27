'use client';

import React, { useEffect, useId, useMemo, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { Switch } from '@/components/ui/switch';
import { useKeyboardInset } from '@/hooks/useKeyboardInset';
import { cn } from '@/lib/utils';
import type { SessionVoice } from '@/services/sessionService';
import { type Person, filterPeople } from './speakerNames';

const EYEBROW = 'font-mono text-[0.75rem] uppercase tracking-[0.12em] text-dim';

/**
 * "Who is this?": one list of people (you, the others in this meeting, the invite, everyone saved), a
 * field that filters it and adds a new name, and, from a transcript line, whether the choice is for every
 * line of this voice or only this one. Tapping a person applies it; there is no Save.
 *
 * Opened from the transcript it also carries the line's context: "Hear it" plays the line, so the voice
 * can be matched to a person by ear.
 */
export function PickSpeakerDialog({
  voice,
  people,
  hasLine = false,
  canName = true,
  onHear,
  onClose,
  onPick,
  onNew,
  onClear,
}: {
  voice: SessionVoice | null;
  people: Person[];
  /** Opened from one transcript line: offers "Every line from this voice". */
  hasLine?: boolean;
  /** False for the person recording's fixed voice: only single lines can move off it. */
  canName?: boolean;
  onHear?: () => void;
  onClose: () => void;
  onPick: (person: Person, everyLine: boolean) => Promise<void>;
  /** A typed name that is nobody in the list; `asMe` when it is the person's own name. */
  onNew: (name: string, everyLine: boolean, asMe: boolean) => Promise<void>;
  onClear: () => Promise<void>;
}) {
  const [query, setQuery] = useState('');
  const [busy, setBusy] = useState(false);
  const [everyLine, setEveryLine] = useState(true);
  /** "Me" with no name yet: the field asks for the person's own name instead of filtering. */
  const [askingMe, setAskingMe] = useState(false);
  const everyId = useId();
  const keyboard = useKeyboardInset(voice !== null);
  useEffect(() => {
    setQuery('');
    setBusy(false);
    setAskingMe(false);
    setEveryLine(canName);
  }, [voice?.id, canName]);

  const typed = query.trim();
  const shown = useMemo(() => {
    const found = filterPeople(people, query);
    // "Me" stays at the top whatever is typed: typing your own name is how you look for it.
    const me = people.find((p) => p.kind === 'me');
    return me && !found.includes(me) ? [me, ...found] : found;
  }, [people, query]);
  const exact = people.find((p) => p.name.trim().toLowerCase() === typed.toLowerCase());
  const scopeEvery = !hasLine || (canName && everyLine);

  const run = async (work: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    await work();
  };
  const pick = (p: Person) => {
    if (p.kind === 'me' && p.detail === 'Add your name') {
      setAskingMe(true);
      setQuery('');
      return;
    }
    void run(() => onPick(p, scopeEvery));
  };

  return (
    <DialogPrimitive.Root open={voice !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-[60] animate-fade bg-scrim" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          style={{ bottom: keyboard, maxHeight: `calc(100% - ${keyboard}px - 24px)` }}
          className="glass-sheet fixed inset-0 z-[60] m-auto flex h-fit w-[380px] max-w-[calc(100%-32px)] animate-rise flex-col overflow-hidden rounded-[22px] p-6 text-fg outline-none"
        >
          <div className="flex items-baseline justify-between gap-3">
            <DialogPrimitive.Title className="text-[1.3125rem] font-bold leading-[1.2] tracking-[-0.025em]">
              {askingMe ? 'What is your name?' : 'Who is this?'}
            </DialogPrimitive.Title>
            {onHear && !askingMe && (
              <button
                type="button"
                onClick={onHear}
                className="-my-3 min-h-11 shrink-0 rounded-md px-1 text-[0.8438rem] font-semibold text-cyan transition-colors hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                Hear it
              </button>
            )}
          </div>
          <p className="mt-2 text-[0.875rem] leading-[1.5] text-ink-muted">
            {askingMe
              ? 'Your voice is saved under it, so the next meeting knows you.'
              : voice && !canName
                ? 'This is your own voice. Move the line to someone else if it was not you.'
                : 'Pick a person or type a name. A voice is named in every meeting it is in.'}
            {!askingMe && canName && scopeEvery && people.some((p) => p.kind === 'meeting') &&
              ' Same person as another speaker? Pick them to combine.'}
          </p>

          <input
            type="text"
            value={query}
            autoFocus
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.nativeEvent.isComposing || !typed) return;
              if (askingMe) void run(() => onNew(typed, scopeEvery, true));
              else if (exact) pick(exact);
              else void run(() => onNew(typed, scopeEvery, false));
            }}
            placeholder={askingMe ? 'Your name' : 'Search or type a name'}
            aria-label={askingMe ? 'Your name' : 'Search or type a name'}
            className="mt-4 min-h-11 py-2 w-full rounded-field border-[0.5px] border-fg/20 bg-hover px-3.5 text-[1rem] text-fg outline-none placeholder:text-dim focus:border-cyan"
          />

          {askingMe ? (
            <div className="mt-4 flex items-center justify-end gap-2.5">
              <button
                type="button"
                onClick={() => setAskingMe(false)}
                className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] text-[0.875rem] font-semibold text-fg"
              >
                Back
              </button>
              <button
                type="button"
                disabled={!typed || busy}
                onClick={() => void run(() => onNew(typed, scopeEvery, true))}
                className="press min-h-11 rounded-full bg-sunset-deep px-[22px] text-[0.875rem] font-semibold text-on-sunset disabled:opacity-40"
              >
                This is me
              </button>
            </div>
          ) : (
            <>
              <div role="list" aria-label="People" className="-mx-2 mt-2 max-h-[264px] min-h-0 overflow-y-auto px-2">
                {shown.map((p) => (
                  <button
                    key={`${p.kind}-${p.name}`}
                    type="button"
                    role="listitem"
                    disabled={busy}
                    onClick={() => pick(p)}
                    className="press flex min-h-11 w-full items-center gap-3 rounded-[12px] px-2 text-left hover:bg-hover disabled:opacity-50"
                  >
                    <span className="flex-1 truncate text-[0.9375rem] font-semibold text-fg">{p.name}</span>
                    <span className={cn('shrink-0 text-[0.7812rem]', p.kind === 'me' ? 'text-cyan' : 'text-dim')}>{p.detail}</span>
                  </button>
                ))}
                {typed && !exact && (
                  <button
                    type="button"
                    role="listitem"
                    disabled={busy}
                    onClick={() => void run(() => onNew(typed, scopeEvery, false))}
                    className="press flex min-h-11 w-full items-center gap-3 rounded-[12px] px-2 text-left hover:bg-hover disabled:opacity-50"
                  >
                    <span className="flex-1 truncate text-[0.9375rem] font-semibold text-cyan">Add “{typed}”</span>
                    <span className="shrink-0 text-[0.7812rem] text-dim">New person</span>
                  </button>
                )}
                {typed && !exact && (
                  <button
                    type="button"
                    role="listitem"
                    disabled={busy}
                    onClick={() => void run(() => onNew(typed, scopeEvery, true))}
                    className="press flex min-h-11 w-full items-center gap-3 rounded-[12px] px-2 text-left hover:bg-hover disabled:opacity-50"
                  >
                    <span className="flex-1 truncate text-[0.9375rem] font-semibold text-cyan">“{typed}” is me</span>
                    <span className="shrink-0 text-[0.7812rem] text-dim">Saves your name</span>
                  </button>
                )}
                {shown.length === 0 && !typed && <p className="py-3 text-[0.8438rem] text-dim">No one saved yet. Type a name.</p>}
              </div>

              {hasLine && canName && (
                <label htmlFor={everyId} className="mt-2 flex min-h-11 cursor-pointer items-center gap-3 border-t border-rule pt-2.5">
                  <span className="flex-1">
                    <span className="block text-[0.875rem] font-semibold text-fg">Every line from this voice</span>
                    <span className="mt-0.5 block text-[0.7812rem] leading-[1.45] text-dim">
                      {everyLine ? 'Names the whole voice.' : 'Only this line changes.'}
                    </span>
                  </span>
                  <Switch id={everyId} size="md" checked={everyLine} onCheckedChange={setEveryLine} />
                </label>
              )}

              <div className="mt-3 flex items-center gap-2.5">
                {canName && voice?.named && (
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => void run(onClear)}
                    className="min-h-11 px-1 text-[0.875rem] font-semibold text-dim hover:text-fg"
                  >
                    Clear the name
                  </button>
                )}
                <span className="flex-1" />
                <button
                  type="button"
                  onClick={onClose}
                  className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] text-[0.875rem] font-semibold text-fg"
                >
                  Cancel
                </button>
              </div>
            </>
          )}
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
