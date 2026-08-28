'use client';

import React from 'react';
import { userFacingFailureReason } from '@/types/sessionFailure';

/**
 * Renders the six distinct session-list row variants keyed off the
 * meeting-row lifecycle `state` (arch spec §1) + optional
 * `finalizing_stage`. Beat 2 of the shape spec: the session is always
 * visible with explicit state — never blank, never missing, never a raw
 * error string.
 *
 * Variants:
 *   intended    — hollow amber ring + "Waiting…" (pre-capture / t=0 hold)
 *   capturing   — live red-dot indicator + "Recording…"
 *   finalizing  — muted sub-stage label (Stopping / Processing / Saving)
 *   saved       — filled checkmark + duration + "Saved"
 *   failed      — warning color + user-facing failure reason (T3)
 *   stopped     — hollow ring + "Stopped" (visually distinct from Saved)
 */
export type SessionLifecycleState =
  | 'intended'
  | 'capturing'
  | 'finalizing'
  | 'saved'
  | 'failed'
  | 'stopped';

export type FinalizingStage = 'stopping' | 'processing' | 'saving';

interface Props {
  state?: SessionLifecycleState | string | null;
  failureReason?: string | null;
  /** Sub-stage inside `finalizing` — surfaces to the reader as
   *  "Stopping…" / "Processing…" / "Saving…" per arch §1.
   */
  finalizingStage?: FinalizingStage | string | null;
  /** Human-formatted duration (e.g. "42m") for `saved` rows. */
  duration?: string | null;
  className?: string;
}

function finalizingLabel(stage: FinalizingStage | string | null | undefined): string {
  switch (stage) {
    case 'stopping': return 'Stopping…';
    case 'processing': return 'Processing…';
    case 'saving': return 'Saving…';
    default: return 'Finalizing…';
  }
}

export function SessionStateBadge({
  state,
  failureReason,
  finalizingStage,
  duration,
  className,
}: Props) {
  const base = className ?? 'mono-label mt-[5px]';
  switch (state) {
    case 'intended':
      // Pre-capture (waiting-for-mic / t=0 hold). Visually distinct from the
      // live red-dot: hollow amber ring so the reader can tell "armed" from
      // "capturing". aria-label matches the copy — no more "Recording" for
      // pre-capture rows.
      return (
        <div className={`${base} flex items-center gap-1.5 text-amber-600`} aria-label="Waiting to record">
          <span className="inline-block h-1.5 w-1.5 rounded-full border border-amber-600" aria-hidden />
          <span>Waiting…</span>
        </div>
      );
    case 'capturing':
      return (
        <div className={`${base} flex items-center gap-1.5 text-red-500`} aria-label="Recording">
          <span className="inline-block h-1.5 w-1.5 rounded-full bg-red-500" aria-hidden />
          <span>Recording…</span>
        </div>
      );
    case 'finalizing':
      return (
        <div className={`${base} text-muted-foreground`} aria-label={finalizingLabel(finalizingStage)}>
          <span>{finalizingLabel(finalizingStage)}</span>
        </div>
      );
    case 'saved':
      // Saved uses a filled checkmark so it's distinguishable at a glance
      // from `stopped` (which uses a hollow ring — reviewer acceptance).
      return (
        <div className={`${base} flex items-center gap-1.5 text-muted-foreground`} aria-label="Saved">
          <span aria-hidden>✓</span>
          <span>{duration ? `${duration} · Saved` : 'Saved'}</span>
        </div>
      );
    case 'failed':
      return (
        <div className={`${base} text-amber-600`} aria-label="Failed">
          <span>{userFacingFailureReason(failureReason)}</span>
        </div>
      );
    case 'stopped':
      return (
        <div className={`${base} flex items-center gap-1.5 text-muted-foreground`} aria-label="Stopped by user">
          <span className="inline-block h-1.5 w-1.5 rounded-full border border-current" aria-hidden />
          <span>Stopped</span>
        </div>
      );
    default:
      // No lifecycle info (pre-migration row the T1 backfill couldn't
      // classify). Render nothing rather than a blank/incorrect state.
      return null;
  }
}
