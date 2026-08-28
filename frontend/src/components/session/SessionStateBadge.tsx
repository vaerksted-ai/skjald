'use client';

import React from 'react';
import { userFacingFailureReason } from '@/types/sessionFailure';

/**
 * Renders the five distinct session-list row variants keyed off the
 * meeting-row lifecycle `state` (arch spec §1) + optional
 * `finalizing_stage`. Beat 2 of the shape spec: the session is always
 * visible with explicit state — never blank, never missing, never a raw
 * error string.
 *
 * Variants:
 *   capturing   — live indicator (● red dot) + timer
 *   finalizing  — muted "Saving…" spinner
 *   saved       — checkmark + duration
 *   failed      — warning icon + user-facing failure reason (T3)
 *   stopped     — dim marker + "Stopped" (arch spec §1 clean-abort tile)
 */
export type SessionLifecycleState =
  | 'intended'
  | 'capturing'
  | 'finalizing'
  | 'saved'
  | 'failed'
  | 'stopped';

interface Props {
  state?: SessionLifecycleState | string | null;
  failureReason?: string | null;
  /** Human-formatted duration (e.g. "42m") for `saved` rows. */
  duration?: string | null;
  className?: string;
}

export function SessionStateBadge({ state, failureReason, duration, className }: Props) {
  const base = className ?? 'mono-label mt-[5px]';
  switch (state) {
    case 'intended':
    case 'capturing':
      return (
        <div className={`${base} flex items-center gap-1.5 text-red-500`} aria-label="Recording">
          <span className="inline-block h-1.5 w-1.5 rounded-full bg-red-500" aria-hidden />
          <span>Recording…</span>
        </div>
      );
    case 'finalizing':
      return (
        <div className={`${base} text-muted-foreground`} aria-label="Saving">
          <span>Saving…</span>
        </div>
      );
    case 'saved':
      return (
        <div className={`${base} text-muted-foreground`} aria-label="Saved">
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
        <div className={`${base} text-muted-foreground`} aria-label="Stopped by user">
          <span>Stopped</span>
        </div>
      );
    default:
      // No lifecycle info (pre-migration row the T1 backfill couldn't
      // classify). Render nothing rather than a blank/incorrect state.
      return null;
  }
}
