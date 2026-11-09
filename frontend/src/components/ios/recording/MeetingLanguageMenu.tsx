'use client';

import React, { useEffect, useId, useState } from 'react';
import { ChevronDown } from 'lucide-react';
import {
  MEETING_LANGUAGES,
  MEETING_LANGUAGE_FOOTER,
  shownLanguages,
  type MeetingLanguage,
} from '@/lib/meetingLanguage';
import { hearingLabel } from '@/lib/recordingFace';

/**
 * The status label top right ("DA · EN · on device") as a button, and the "Language of this
 * meeting" menu it opens (design handoff v5.1, "Recording"). Auto-detect is the default and
 * comes back for every new recording. The menu is a glass card hanging under the label.
 */
export function MeetingLanguageControl({
  choice,
  onChange,
  heard,
  where,
  phone,
}: {
  choice: MeetingLanguage;
  onChange: (next: MeetingLanguage) => void;
  /** Language codes heard so far (what Auto-detect is following). */
  heard: string[];
  /** "on device" / "cloud" / "on this Mac". */
  where: string;
  phone: boolean;
}) {
  const [open, setOpen] = useState(false);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open]);

  return (
    <>
      <button
        type="button"
        aria-label="Meeting language"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((o) => !o)}
        className="relative z-40 flex min-w-0 items-center gap-1.5 rounded-full border-[0.5px] border-on-sunset/40 bg-on-sunset/[0.14] px-3 py-1.5 font-mono text-eyebrow uppercase tracking-[0.08em] text-on-sunset before:absolute before:inset-x-0 before:-inset-y-1.5 before:content-['']"
      >
        <span className="truncate">{hearingLabel(shownLanguages(choice, heard), where)}</span>
        <ChevronDown aria-hidden className="h-2.5 w-2.5 shrink-0" strokeWidth={3} />
      </button>
      {open && (
        <>
          <button
            type="button"
            aria-label="Close the language menu"
            tabIndex={-1}
            onClick={() => setOpen(false)}
            className="absolute inset-0 z-30 cursor-default"
          />
          <div
            id={menuId}
            role="menu"
            aria-label="Language of this meeting"
            className={`glass-sheet absolute z-40 w-[280px] animate-rise rounded-[20px] p-2.5 font-sans normal-case tracking-normal text-fg shadow-[0_20px_50px_rgba(0,0,0,0.4)] ${
              phone ? 'right-5 top-[calc(env(safe-area-inset-top)+64px)]' : 'right-6 top-[68px]'
            }`}
          >
            <div className="px-2.5 pb-1.5 pt-2 text-[0.875rem] font-bold">Language of this meeting</div>
            {MEETING_LANGUAGES.map((o) => {
              const on = o.id === choice;
              return (
                <button
                  key={o.id}
                  type="button"
                  role="menuitemradio"
                  aria-checked={on}
                  onClick={() => {
                    onChange(o.id);
                    setOpen(false);
                  }}
                  className={`flex min-h-11 w-full items-center gap-2.5 rounded-xl p-2.5 text-left text-[0.9375rem] font-semibold text-fg ${
                    on ? 'bg-seg-on' : 'hover:bg-seg-on/60'
                  }`}
                >
                  <span className="flex-1">
                    <span className="block">{o.label}</span>
                    <span className="mt-px block text-[0.7812rem] font-normal leading-[1.35] text-lede">{o.sub(heard)}</span>
                  </span>
                  {on && <span className="text-cyan">On</span>}
                </button>
              );
            })}
            <div className="px-2.5 pb-2 pt-2 text-[0.7812rem] leading-[1.4] text-lede">{MEETING_LANGUAGE_FOOTER}</div>
          </div>
        </>
      )}
    </>
  );
}
