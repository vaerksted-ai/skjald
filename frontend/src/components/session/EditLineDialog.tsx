'use client';

import React, { useEffect, useId, useRef, useState } from 'react';
import { Switch } from '@/components/ui/switch';
import { cn } from '@/lib/utils';
import { sessionService } from '@/services/sessionService';
import { IosSheet } from '../ios/IosSheet';
import { usePresentation } from '../ios/presentation';
import { applyChoice, type EditResult, type EditTarget, uncertainNote } from './lineCorrection';
import { formatMoment } from './sessionFormat';

const EYEBROW = 'pb-2 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted';

/** A 44 px hit area drawn with an invisible ::before, so the chip keeps the prototype's look. */
const CHIP =
  'relative rounded-full border-[1.5px] font-semibold transition-colors before:absolute before:inset-x-0 before:-inset-y-[6px] before:content-[""] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring';

function chipTone(on: boolean): string {
  return on ? 'border-ink bg-ink text-paper' : 'border-hairline text-ink-secondary hover:border-ink-muted';
}

/**
 * Correct a line (design handoff, "Correct a line"): who said it, whether that renames the
 * voice everywhere, what the engine may have meant for a word it was unsure of, and what was
 * said. The original stays; this is an overlay. A centred card on iPad and Mac, a bottom sheet
 * on iPhone.
 */
export function EditLineDialog({
  meetingId,
  target,
  speakers,
  onHear,
  onCancel,
  onSave,
}: {
  meetingId: string;
  target: EditTarget | null;
  speakers: { id: string; name: string }[];
  onHear: () => void;
  onCancel: () => void;
  onSave: (result: EditResult) => void;
}) {
  // The card animates out after `target` is gone; keep drawing the line it was showing.
  const shown = useRef<EditTarget | null>(null);
  if (target) shown.current = target;
  const line = target ?? shown.current;

  return (
    <IosSheet open={target !== null} onClose={onCancel} label="Correct a line" width={520}>
      {line && (
        <EditLineForm
          key={line.lineId}
          meetingId={meetingId}
          target={line}
          speakers={speakers}
          onHear={onHear}
          onCancel={onCancel}
          onSave={onSave}
        />
      )}
    </IosSheet>
  );
}

function EditLineForm({
  meetingId,
  target,
  speakers,
  onHear,
  onCancel,
  onSave,
}: {
  meetingId: string;
  target: EditTarget;
  speakers: { id: string; name: string }[];
  onHear: () => void;
  onCancel: () => void;
  onSave: (result: EditResult) => void;
}) {
  const onSheet = usePresentation() === 'sheet';
  const [text, setText] = useState(target.text);
  const [speakerId, setSpeakerId] = useState(target.speakerId);
  const [everyLine, setEveryLine] = useState(true);
  const [heard, setHeard] = useState<string | null>(target.uncertainWord);
  const [options, setOptions] = useState<string[]>([]);
  const [picked, setPicked] = useState<string | null>(null);
  const [addToVocabulary, setAddToVocabulary] = useState(true);
  const textArea = useRef<HTMLTextAreaElement>(null);
  const everyId = useId();
  const vocabularyId = useId();

  useEffect(() => {
    const el = textArea.current;
    if (!el) return;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, []);

  useEffect(() => {
    if (!target.lowConfidence) return;
    let cancelled = false;
    sessionService
      .lineSuggestions(meetingId, target.lineId)
      .then((s) => {
        if (cancelled) return;
        if (s.heard) setHeard(s.heard);
        setOptions(Array.from(new Set(s.options.map((o) => o.trim()).filter(Boolean))).slice(0, 3));
      })
      .catch((err) => console.warn('Suggestions for the line are unavailable:', err));
    return () => {
      cancelled = true;
    };
  }, [meetingId, target.lineId, target.lowConfidence]);

  const speakerChanged = speakerId !== null && speakerId !== target.speakerId;
  const moment = formatMoment(target.t);

  const choose = (option: string) => {
    setText((current) => applyChoice(current, [picked, heard], option));
    setPicked(option);
  };

  const save = () =>
    onSave({
      text,
      speakerId,
      everyLineFromVoice: everyLine,
      addToVocabulary: picked !== null ? addToVocabulary : undefined,
    });

  return (
    <>
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="text-[1.25rem] font-bold tracking-[-0.025em] text-ink">
          {moment ? `Line at ${moment}` : 'Correct a line'}
        </h2>
        {target.t !== null && (
          <button
            type="button"
            onClick={onHear}
            className="-my-3 min-h-11 shrink-0 rounded-md px-1 text-[0.8438rem] font-semibold text-accent transition-colors hover:text-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          >
            Hear it
          </button>
        )}
      </div>

      {speakers.length > 0 && (
        <>
          <div className={EYEBROW}>Who said it</div>
          <div role="group" aria-label="Who said it" className="flex flex-wrap gap-[7px]">
            {speakers.map((sp) => (
              <button
                key={sp.id}
                type="button"
                aria-pressed={sp.id === speakerId}
                onClick={() => setSpeakerId(sp.id)}
                className={cn(CHIP, 'px-[13px] py-[7px] text-[0.8438rem]', chipTone(sp.id === speakerId))}
              >
                {sp.name}
              </button>
            ))}
          </div>
          {speakerChanged && (
            <label
              htmlFor={everyId}
              className="mt-3.5 flex min-h-11 cursor-pointer items-center gap-3.5 border-y border-hairline py-3"
            >
              <span className="flex-1">
                <span className="block text-[0.9062rem] font-semibold text-ink">Every line from this voice</span>
                <span className="mt-0.5 block text-[0.7812rem] leading-[1.45] text-ink-secondary">
                  {everyLine
                    ? 'Renames this voice everywhere it appears, in every session.'
                    : 'Only this line changes.'}
                </span>
              </span>
              <Switch id={everyId} size="md" checked={everyLine} onCheckedChange={setEveryLine} />
            </label>
          )}
        </>
      )}

      {target.lowConfidence && (
        <div className="mb-3.5 mt-4 rounded-[13px] border border-signal/[0.28] bg-signal/5 px-3.5 py-[13px]">
          <div className="text-[0.8438rem] leading-[1.45] text-ink [text-wrap:pretty]">
            {uncertainNote({
              confidence: target.confidence,
              heard,
              hasOptions: options.length > 0,
              picked: picked !== null,
            })}
          </div>
          {options.length > 0 && (
            <>
              <div role="group" aria-label="Did it mean" className="mt-2.5 flex flex-wrap gap-[7px]">
                {options.map((option) => (
                  <button
                    key={option}
                    type="button"
                    aria-pressed={option === picked}
                    onClick={() => choose(option)}
                    className={cn(CHIP, 'px-3 py-1.5 text-[0.8125rem]', chipTone(option === picked))}
                  >
                    {option}
                  </button>
                ))}
              </div>
              <label
                htmlFor={vocabularyId}
                className="mt-3 flex min-h-11 cursor-pointer items-center gap-3 border-t border-ink/10 pt-[11px]"
              >
                <span className="flex-1 text-[0.8438rem] text-ink">Add the choice to Vocabulary</span>
                <Switch
                  id={vocabularyId}
                  size="dialog"
                  checked={addToVocabulary}
                  onCheckedChange={setAddToVocabulary}
                />
              </label>
            </>
          )}
        </div>
      )}

      <div className={EYEBROW}>What was said</div>
      <textarea
        ref={textArea}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
            e.preventDefault();
            save();
          }
        }}
        rows={2}
        aria-label="What was said"
        className="block w-full resize-none rounded-[11px] border-[0.5px] border-ink/[0.16] bg-lift/80 px-3.5 py-2.5 text-[0.9375rem] leading-[1.45] text-ink focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring [.ios-shell_&]:text-[1rem]"
      />
      <p className="mt-2 text-[0.7812rem] leading-[1.5] text-ink-muted">
        The original stays in the file. Corrections feed the outcome the next time it is written.
      </p>
      <div className={cn('mt-[18px] flex gap-2.5', !onSheet && 'justify-end')}>
        <button
          type="button"
          onClick={onCancel}
          className={cn(
            'press min-h-11 rounded-full border-[0.5px] border-fg/20 px-[18px] py-[11px] text-[0.875rem] font-semibold text-ink transition-colors hover:bg-surface/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-1',
          )}
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={save}
          className={cn(
            'press min-h-11 rounded-full bg-sunset-deep px-[22px] py-[11px] text-[0.875rem] font-semibold text-on-sunset focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
            onSheet && 'flex-[1.4]',
          )}
        >
          Save
        </button>
      </div>
    </>
  );
}
