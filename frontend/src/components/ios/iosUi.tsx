'use client';

import React from 'react';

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
    <div className="glass flex min-h-[50px] items-center !rounded-[14px] px-3.5">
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
          mono ? 'font-mono text-[0.875rem]' : 'text-[1rem]'
        }`}
      />
    </div>
  );
}
