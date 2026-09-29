'use client';

import React from 'react';
import { ChevronRight } from 'lucide-react';

export { IosSwitch } from './session/IosEditLineSheet';

/** Mono uppercase section label (design token: eyebrow). */
export function Eyebrow({ children, className = '' }: { children: React.ReactNode; className?: string }) {
  return <div className={`font-mono text-eyebrow uppercase text-ink-muted ${className}`}>{children}</div>;
}

/** The prototype's glassy text field (min 48 px). */
export function TextField({
  value,
  onChange,
  placeholder,
  mono = false,
  autoFocus,
  label,
  onEnter,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  mono?: boolean;
  autoFocus?: boolean;
  label: string;
  onEnter?: () => void;
}) {
  return (
    <div className="flex min-h-12 items-center rounded-[13px] border-[0.5px] border-ink/[0.16] bg-white/60 px-3.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.9)]">
      <input
        type="text"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') onEnter?.();
        }}
        placeholder={placeholder}
        aria-label={label}
        autoFocus={autoFocus}
        autoCapitalize={mono ? 'off' : undefined}
        autoCorrect={mono ? 'off' : undefined}
        spellCheck={mono ? false : undefined}
        className={`min-w-0 flex-1 bg-transparent text-ink outline-none placeholder:text-ink-muted ${
          mono ? 'font-mono text-[14px]' : 'text-[16px]'
        }`}
      />
    </div>
  );
}

/** A settings row: title, mono meta, chevron. */
export function NavRow({
  title,
  meta,
  onClick,
  topBorder = false,
}: {
  title: string;
  meta?: string;
  onClick: () => void;
  topBorder?: boolean;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`flex w-full items-center gap-3 border-b border-hairline py-[18px] text-left active:bg-surface-raised ${
        topBorder ? 'border-t' : ''
      }`}
    >
      <span className="min-w-0 flex-1">
        <span className="block text-[16px] font-semibold text-ink">{title}</span>
        {meta && <span className="mt-1 block truncate font-mono text-meta uppercase text-ink-muted">{meta}</span>}
      </span>
      <ChevronRight aria-hidden className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={2} />
    </button>
  );
}
