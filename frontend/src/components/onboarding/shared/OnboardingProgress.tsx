import React from 'react';

/**
 * The bar on top of the first-run screens (README v5.1): `step` of `of`, a thin track with the
 * sunset fill and a mono count. Decoration for a sighted reader; the role carries the same
 * numbers for VoiceOver.
 */
export function OnboardingProgress({ step, of, label }: { step: number; of: number; label: string }) {
  return (
    <div className="pointer-events-none fixed inset-x-0 top-0 z-20 px-8 pt-[max(18px,calc(env(safe-area-inset-top)+8px))] md:px-16">
      <div className="mx-auto flex max-w-[520px] items-center gap-3">
        <div
          role="progressbar"
          aria-label="Setup progress"
          aria-valuemin={1}
          aria-valuemax={of}
          aria-valuenow={step}
          aria-valuetext={label}
          className="h-1 flex-1 overflow-hidden rounded-full bg-track"
        >
          <div
            className="h-full rounded-full bg-sunset transition-[width] duration-300 motion-reduce:transition-none"
            style={{ width: `${(step / of) * 100}%` }}
          />
        </div>
        <span className="font-mono text-eyebrow uppercase text-dim">{label}</span>
      </div>
    </div>
  );
}
