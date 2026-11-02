'use client';

import React, { useEffect, useId, useState } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import { Switch } from '@/components/ui/switch';
import { useKeyboardInset } from '@/hooks/useKeyboardInset';
import { getMyName, setMyName } from '@/lib/myName';
import { cn } from '@/lib/utils';
import type { SessionVoice } from '@/services/sessionService';

/** Who a line may be given to: the speakers already in this meeting. */
export interface OtherSpeaker {
  id: string;
  name: string;
}

const EYEBROW = 'font-mono text-[12px] uppercase tracking-[0.12em] text-dim';

/**
 * Names one voice (or clears its name). A name applies in every meeting the voice is in.
 *
 * Opened from the transcript it also carries the line's context: "Hear it" plays the line, so the
 * voice can be matched to a person by ear, and `others` lists the speakers already in the meeting
 * so the line (or the whole voice) can be given to one of them instead of naming a new person.
 */
export function RenameVoiceDialog({
  voice,
  guesses,
  others = [],
  canName = true,
  onHear,
  onClose,
  onSave,
  onAssign,
}: {
  voice: SessionVoice | null;
  guesses: string[];
  others?: OtherSpeaker[];
  /** False for the person recording: their voice keeps its name, but a line can still be moved off it. */
  canName?: boolean;
  onHear?: () => void;
  onClose: () => void;
  onSave: (voice: SessionVoice, name: string) => Promise<void>;
  /** `everyLine` false: only the line that was opened. Offered only with `others`. */
  onAssign?: (voice: SessionVoice, other: OtherSpeaker, everyLine: boolean) => Promise<void>;
}) {
  const [draft, setDraft] = useState('');
  const [busy, setBusy] = useState(false);
  const [everyLine, setEveryLine] = useState(true);
  const [myName, setMyNameState] = useState<string | null>(null);
  /** The typed name is the person's own: remembered so the next meeting is one tap. */
  const [isMe, setIsMe] = useState(false);
  const meId = useId();
  const everyId = useId();
  const keyboard = useKeyboardInset(voice !== null);
  useEffect(() => {
    setDraft(voice?.named ? voice.name : '');
    setBusy(false);
    setEveryLine(canName);
    setIsMe(false);
    setMyNameState(getMyName());
  }, [voice, canName]);

  const save = async (name: string) => {
    if (!voice || busy) return;
    setBusy(true);
    if (isMe && name.trim()) setMyName(name);
    await onSave(voice, name.trim());
  };

  const assign = async (other: OtherSpeaker) => {
    if (!voice || busy || !onAssign) return;
    setBusy(true);
    await onAssign(voice, other, canName && everyLine);
  };

  const assignable = onAssign ? others.filter((o) => o.id !== voice?.id) : [];

  return (
    <DialogPrimitive.Root open={voice !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogPrimitive.Portal>
        <DialogPrimitive.Overlay className="fixed inset-0 z-[60] animate-fade bg-scrim" />
        <DialogPrimitive.Content
          aria-describedby={undefined}
          style={{ bottom: keyboard, maxHeight: `calc(100% - ${keyboard}px - 24px)` }}
          className="glass-sheet fixed inset-0 z-[60] m-auto h-fit w-[380px] max-w-[calc(100%-32px)] animate-rise overflow-y-auto rounded-[22px] p-6 text-fg outline-none"
        >
          <div className="flex items-baseline justify-between gap-3">
            <DialogPrimitive.Title className="text-[21px] font-bold leading-[1.2] tracking-[-0.025em]">
              Who is this?
            </DialogPrimitive.Title>
            {onHear && (
              <button
                type="button"
                onClick={onHear}
                className="-my-3 min-h-11 shrink-0 rounded-md px-1 text-[13.5px] font-semibold text-cyan transition-colors hover:text-fg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
              >
                Hear it
              </button>
            )}
          </div>
          <p className="mt-2 text-[14px] leading-[1.5] text-ink-muted">
            {canName
              ? 'Name a voice once and it is named in every meeting it is in.'
              : 'This is your own voice. Move the line to someone else if it was not you.'}
          </p>

          {assignable.length > 0 && (
            <div className="mt-4">
              <div className={EYEBROW}>Already in this meeting</div>
              <div role="group" aria-label="Already in this meeting" className="mt-2 flex flex-wrap gap-1.5">
                {assignable.map((o) => (
                  <button
                    key={o.id}
                    type="button"
                    disabled={busy}
                    onClick={() => void assign(o)}
                    className="press relative min-h-9 rounded-full border-[0.5px] border-fg/20 px-3 text-[13.5px] font-semibold text-fg before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] hover:border-cyan hover:text-cyan disabled:opacity-50"
                  >
                    {o.name}
                  </button>
                ))}
              </div>
              {canName && (
                <label
                  htmlFor={everyId}
                  className="mt-3 flex min-h-11 cursor-pointer items-center gap-3 border-y border-rule py-2.5"
                >
                  <span className="flex-1">
                    <span className="block text-[14px] font-semibold text-fg">Every line from this voice</span>
                    <span className="mt-0.5 block text-[12.5px] leading-[1.45] text-dim">
                      {everyLine ? 'Merges this voice into the one you pick.' : 'Only this line changes.'}
                    </span>
                  </span>
                  <Switch id={everyId} size="md" checked={everyLine} onCheckedChange={setEveryLine} />
                </label>
              )}
            </div>
          )}

          {canName && (
            <>
              {guesses.length > 0 && (
                <div className="mt-4">
                  <div className={EYEBROW}>From the invite</div>
                  <div className="mt-2 flex flex-wrap gap-1.5">
                    {guesses.map((g) => (
                      <button
                        key={g}
                        type="button"
                        disabled={busy}
                        onClick={() => void save(g)}
                        className="press relative min-h-9 rounded-full border-[0.5px] border-fg/20 px-3 text-[13.5px] font-semibold text-fg before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] hover:border-cyan hover:text-cyan disabled:opacity-50"
                      >
                        {g}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              {myName && !(voice?.named && voice.name === myName) && (
                <div className="mt-4">
                  <div className={EYEBROW}>This is me</div>
                  <div className="mt-2 flex flex-wrap gap-1.5">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void save(myName)}
                      className="press relative min-h-9 rounded-full border-[0.5px] border-fg/20 px-3 text-[13.5px] font-semibold text-fg before:absolute before:-inset-y-1 before:inset-x-0 before:content-[''] hover:border-cyan hover:text-cyan disabled:opacity-50"
                    >
                      Me, {myName}
                    </button>
                  </div>
                </div>
              )}
              {assignable.length > 0 && <div className={cn(EYEBROW, 'mt-4')}>Or a new name</div>}
              <input
                type="text"
                value={draft}
                autoFocus
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.nativeEvent.isComposing && draft.trim()) void save(draft);
                }}
                placeholder="A name"
                aria-label="Name"
                className={cn(
                  'h-11 w-full rounded-field border-[0.5px] border-fg/20 bg-hover px-3.5 text-[16px] text-fg outline-none placeholder:text-dim focus:border-cyan',
                  assignable.length > 0 ? 'mt-2' : 'mt-4',
                )}
              />
              {!myName && (
                <label htmlFor={meId} className="mt-3 flex min-h-11 cursor-pointer items-center gap-3">
                  <span className="flex-1">
                    <span className="block text-[14px] font-semibold text-fg">This is me</span>
                    <span className="mt-0.5 block text-[12.5px] leading-[1.45] text-dim">
                      Remembers this name as yours, and your voice, so the next meeting knows you.
                    </span>
                  </span>
                  <Switch id={meId} size="md" checked={isMe} onCheckedChange={setIsMe} />
                </label>
              )}
            </>
          )}
          <div className="mt-5 flex items-center gap-2.5">
            {canName && voice?.named && (
              <button
                type="button"
                onClick={() => void save('')}
                className="min-h-11 px-1 text-[14px] font-semibold text-dim hover:text-fg"
              >
                Clear the name
              </button>
            )}
            <span className="flex-1" />
            <button
              type="button"
              onClick={onClose}
              className="press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] text-[14px] font-semibold text-fg"
            >
              Cancel
            </button>
            {canName && (
              <button
                type="button"
                disabled={!draft.trim() || busy}
                onClick={() => void save(draft)}
                className="press min-h-11 rounded-full bg-sunset px-[22px] text-[14px] font-semibold text-on-sunset disabled:opacity-40"
              >
                Save
              </button>
            )}
          </div>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
