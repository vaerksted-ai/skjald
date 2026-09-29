'use client';

import React, { useEffect, useState } from 'react';
import { IosSheet } from '../IosSheet';
import { formatClock } from '../recording/recordingUi';

export interface EditTarget {
  lineId: string;
  t: number | null;
  speakerId: string | null;
  text: string;
}

export interface EditResult {
  text: string;
  speakerId: string | null;
  everyLineFromVoice: boolean;
}

/** iOS-style switch: 48 × 29, accent when on (design prototype). */
export function IosSwitch({ on }: { on: boolean }) {
  return (
    <span
      aria-hidden
      className={`flex h-[29px] w-12 shrink-0 rounded-full p-[2.5px] transition-colors duration-200 ${
        on ? 'justify-end bg-accent' : 'justify-start bg-hairline'
      }`}
    >
      <span className="h-6 w-6 rounded-full bg-[#FAFAF8] shadow-[0_1px_3px_rgba(0,0,0,0.2)]" />
    </span>
  );
}

/**
 * Edit a transcript line (design handoff §8): who said it, whether that
 * renames the voice everywhere, and what was said. The original stays; this
 * is an overlay.
 */
export function IosEditLineSheet({
  target,
  speakers,
  onHear,
  onCancel,
  onSave,
}: {
  target: EditTarget | null;
  speakers: { id: string; name: string }[];
  onHear: () => void;
  onCancel: () => void;
  onSave: (result: EditResult) => void;
}) {
  const [text, setText] = useState('');
  const [speakerId, setSpeakerId] = useState<string | null>(null);
  const [everyLine, setEveryLine] = useState(true);

  useEffect(() => {
    if (!target) return;
    setText(target.text);
    setSpeakerId(target.speakerId);
    setEveryLine(true);
  }, [target]);

  const save = () => onSave({ text, speakerId, everyLineFromVoice: everyLine });

  return (
    <IosSheet open={target !== null} onClose={onCancel} label="Edit line" width={520}>
      <div className="flex items-baseline justify-between">
        <h2 className="text-[21px] font-bold tracking-[-0.025em] text-ink">Line at {formatClock(target?.t ?? 0)}</h2>
        <button type="button" onClick={onHear} className="min-h-11 text-[14.5px] font-semibold text-accent">
          Hear it
        </button>
      </div>

      {speakers.length > 0 && (
        <>
          <div className="pb-2.5 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted">Who said it</div>
          <div className="flex flex-wrap gap-2">
            {speakers.map((sp) => {
              const on = sp.id === speakerId;
              return (
                <button
                  key={sp.id}
                  type="button"
                  aria-pressed={on}
                  onClick={() => setSpeakerId(sp.id)}
                  className={`min-h-11 rounded-full border-[1.5px] px-3.5 py-2 text-[14px] font-semibold ${
                    on ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-secondary'
                  }`}
                >
                  {sp.name}
                </button>
              );
            })}
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={everyLine}
            onClick={() => setEveryLine((v) => !v)}
            className="mt-3.5 flex w-full items-center gap-4 border-y border-hairline py-[13px] text-left"
          >
            <span className="flex-1">
              <span className="block text-[15px] font-semibold text-ink">Every line from this voice</span>
              <span className="mt-0.5 block text-[13.5px] leading-[1.45] text-ink-secondary">
                {everyLine ? 'Renames this voice everywhere it appears, in every session.' : 'Only this line changes.'}
              </span>
            </span>
            <IosSwitch on={everyLine} />
          </button>
        </>
      )}

      <div className="pb-2.5 pt-[18px] font-mono text-eyebrow uppercase text-ink-muted">What was said</div>
      <div className="flex min-h-12 items-center rounded-[13px] border-[0.5px] border-ink/[0.16] bg-white/60 px-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
        <input
          type="text"
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter') save();
          }}
          aria-label="What was said"
          className="min-w-0 flex-1 bg-transparent text-[16px] text-ink outline-none"
        />
      </div>
      <p className="mt-2 text-[13px] leading-normal text-ink-muted">
        The original stays in the file. Corrections feed the outcome the next time it is written.
      </p>
      <div className="mt-[18px] flex gap-2.5">
        <button
          type="button"
          onClick={onCancel}
          className="flex-1 rounded-field border-[1.5px] border-hairline p-3.5 text-[15px] font-semibold text-ink active:bg-surface-raised"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={save}
          className="flex-[1.4] rounded-field bg-ink p-3.5 text-[15.5px] font-semibold text-surface active:opacity-90"
        >
          Save
        </button>
      </div>
    </IosSheet>
  );
}
