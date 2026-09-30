'use client';

import React from 'react';
import { toast } from 'sonner';
import { TOAST_MS } from './shareState';

const TOAST_ID = 'skjald-send';

/**
 * The confirmation after a send (design handoff v5): a sunset pill at the top,
 * 2.2 s. A problem is a glass pill with pink text instead, since sunset is the
 * primary action's colour. `pending` stays until the next call replaces it (one
 * toast at a time, by id). Works from anywhere: the popover has closed by then.
 */
export function sendToast(message: string, kind: 'ok' | 'problem' | 'pending' = 'ok') {
  const look =
    kind === 'problem'
      ? 'glass text-pink'
      : 'bg-sunset text-on-sunset shadow-pill motion-reduce:animate-none';
  toast.custom(
    () => (
      <span
        role="status"
        className={`animate-rise rounded-full px-[18px] py-2.5 text-[14px] font-semibold ${look}`}
      >
        {message}
      </span>
    ),
    { id: TOAST_ID, position: 'top-center', duration: kind === 'pending' ? Infinity : TOAST_MS },
  );
}
