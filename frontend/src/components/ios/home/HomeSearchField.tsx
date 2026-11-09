'use client';

import React from 'react';
import { Search } from 'lucide-react';
import { useIosHome } from './IosHomeContext';

/**
 * The inline search field (design handoff v5): it takes the title's place, cyan on
 * cyan-fill, with Cancel beside it. Shared by the iPhone header and the iPad/Mac sidebar.
 */
export function HomeSearchField({
  compact = false,
  inputRef,
}: {
  compact?: boolean;
  inputRef?: React.RefObject<HTMLInputElement>;
}) {
  const { sessions, search, setSearch } = useIosHome();
  const placeholder = `Search ${sessions.length} ${sessions.length === 1 ? 'meeting' : 'meetings'}`;
  return (
    <>
      <div
        className={`flex min-w-0 flex-1 animate-fade items-center gap-[9px] rounded-[12px] border-[0.5px] border-cyan/50 bg-cyan/[0.06] ${
          compact ? 'min-h-11 py-2 px-3' : 'min-h-11 py-2 px-[13px]'
        }`}
      >
        <Search aria-hidden className="h-[15px] w-[15px] shrink-0 text-cyan" strokeWidth={2} />
        {/* 16 px on the phone: anything smaller makes iOS zoom the page when the field is focused. */}
        <input
          ref={inputRef}
          type="text"
          inputMode="search"
          enterKeyHint="search"
          autoFocus
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          value={search ?? ''}
          onChange={(e) => setSearch(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') setSearch(null);
          }}
          placeholder={placeholder}
          aria-label={placeholder}
          className={`min-w-0 flex-1 bg-transparent text-fg outline-none placeholder:text-dim ${
            compact ? 'text-[0.9375rem]' : 'text-[1rem]'
          }`}
        />
      </div>
      <button
        type="button"
        onClick={() => setSearch(null)}
        className={`min-h-11 shrink-0 px-1 font-semibold text-cyan ${compact ? 'text-[0.9062rem]' : 'text-[0.9375rem]'}`}
      >
        Cancel
      </button>
    </>
  );
}
