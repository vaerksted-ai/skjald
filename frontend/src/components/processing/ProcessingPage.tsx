'use client';

import React from 'react';
import { useIsIOSPhone } from '@/hooks/usePlatform';

/**
 * The inline page shared by Unfinished and a failed write-up (design handoff v5): a pink
 * eyebrow, the title, a serif line, and the two actions. The phone fills the width; iPad and
 * Mac keep it to 620 px with larger type.
 */
export function ProcessingPage({
  eyebrow,
  title,
  body,
  problem,
  children,
}: {
  eyebrow: string;
  title: string;
  body: string;
  /** What went wrong just now (a retry that failed), under the body. */
  problem?: string | null;
  /** The actions. */
  children: React.ReactNode;
}) {
  const phone = useIsIOSPhone();
  return (
    <div
      className={`flex h-full w-full flex-1 animate-fade flex-col justify-center overflow-y-auto motion-reduce:animate-none ${
        phone ? 'gap-[18px] px-8 py-[60px]' : 'max-w-[620px] gap-5 p-[60px]'
      }`}
      style={
        phone
          ? { paddingTop: 'calc(env(safe-area-inset-top) + 60px)', paddingBottom: 'calc(env(safe-area-inset-bottom) + 48px)' }
          : undefined
      }
    >
      <div className="font-mono text-eyebrow uppercase text-pink">{eyebrow}</div>
      <h1
        className={`font-bold text-fg [text-wrap:pretty] ${
          phone ? 'text-[28px] leading-[1.15] tracking-[-0.03em]' : 'text-[38px] leading-[1.1] tracking-[-0.035em]'
        }`}
      >
        {title}
      </h1>
      <p className={`font-serif leading-[1.5] text-lede [text-wrap:pretty] ${phone ? 'text-[17px]' : 'text-[18px]'}`}>{body}</p>
      {problem && (
        <p role="alert" className="text-[14px] leading-[1.45] text-pink">
          {problem}
        </p>
      )}
      <div className="mt-2 flex gap-2.5">{children}</div>
    </div>
  );
}

/** The glass button beside the sunset one: "Read 31 min". */
export function GlassButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="glass h-14 px-[22px] text-[15px] font-semibold text-fg transition-transform active:scale-[0.98]"
    >
      {label}
    </button>
  );
}

/** The sunset button: the one primary action. */
export function SunsetButton({ label, onClick, disabled }: { label: string; onClick: () => void; disabled?: boolean }) {
  const phone = useIsIOSPhone();
  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`h-14 rounded-full bg-sunset text-[16px] font-semibold text-on-sunset shadow-pill transition-transform active:scale-[0.98] disabled:opacity-50 ${
        phone ? 'flex-1' : 'px-9'
      }`}
    >
      {label}
    </button>
  );
}
