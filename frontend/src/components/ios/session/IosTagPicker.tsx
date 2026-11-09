'use client';

import React, { useEffect, useState } from 'react';
import { IosSheet } from '../IosSheet';
import { usePresentation } from '../presentation';

export interface DestinationRuleInfo {
  name: string;
  autoTag: string | null;
}

/**
 * The tag's rule sentence (design handoff §9). Rules live on destinations;
 * setting a tag never sends by itself.
 */
export function tagRuleLine(tag: string | null, destinations: DestinationRuleInfo[], desk = false): string | null {
  if (!tag) return null;
  const rule = destinations.find((d) => d.autoTag && d.autoTag.toLowerCase() === tag.toLowerCase());
  return rule
    ? `${tag} sends its outcome to ${rule.name} on its own. Change that under ${desk ? 'Settings › ' : ''}Destinations.`
    : `Nothing is sent for ${tag} unless you ${desk ? 'click' : 'tap'} Send. A new tag starts with no rule.`;
}

/**
 * Tag picker (design prototype): existing tags as chips, a new-tag field with
 * Add (Enter adds), and the rule line. Tapping the selected chip untags.
 */
export function IosTagPicker({
  open,
  sessionTitle,
  currentTag,
  tags,
  destinations,
  onPick,
  onClose,
}: {
  open: boolean;
  sessionTitle: string;
  currentTag: string | null;
  tags: string[];
  destinations: DestinationRuleInfo[];
  onPick: (tag: string | null) => void;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState('');
  useEffect(() => {
    if (!open) setDraft('');
  }, [open]);

  const add = () => {
    const name = draft.trim();
    if (name) onPick(name);
  };
  const desk = usePresentation() === 'dialog';
  const rule = tagRuleLine(currentTag, destinations, desk);

  return (
    <IosSheet open={open} onClose={onClose} label="Tag this session" width={440}>
      <h2 className="text-[1.3125rem] font-bold leading-[1.2] tracking-[-0.025em] text-ink">Tag “{sessionTitle}”</h2>
      {tags.length > 0 && (
        <div className="mt-4 flex flex-wrap gap-2">
          {tags.map((tag) => {
            const on = !!currentTag && currentTag.toLowerCase() === tag.toLowerCase();
            return (
              <button
                key={tag}
                type="button"
                aria-pressed={on}
                onClick={() => onPick(on ? null : tag)}
                className={`min-h-11 rounded-full border-[1.5px] px-[15px] py-[9px] text-[0.9062rem] font-semibold transition-colors ${
                  on ? 'border-ink bg-ink text-paper' : 'border-hairline text-ink-secondary hover:border-ink-muted'
                }`}
              >
                {tag}
              </button>
            );
          })}
        </div>
      )}
      <div className="mt-3.5 flex items-center gap-2.5">
        <div className="flex min-h-[46px] flex-1 items-center rounded-[13px] border-[0.5px] border-ink/[0.16] bg-lift/60 px-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
          <input
            type="text"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Enter') add();
            }}
            placeholder="New tag, e.g. Hiring"
            aria-label="New tag"
            className="min-w-0 flex-1 bg-transparent text-[0.9688rem] text-ink outline-none placeholder:text-ink-muted"
          />
        </div>
        <button
          type="button"
          onClick={add}
          className="min-h-[46px] py-2 rounded-[13px] bg-ink px-4 text-[0.9062rem] font-semibold text-paper active:opacity-90"
        >
          Add
        </button>
      </div>
      {rule && <p className="mt-4 text-[0.9062rem] leading-normal text-ink-secondary">{rule}</p>}
    </IosSheet>
  );
}
