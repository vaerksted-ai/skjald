'use client';

import { useCallback, useEffect, useState } from 'react';
import type { CardPerson } from '@/lib/watch';
import { watchService } from '@/services/watchService';

/**
 * The watch asked for the participant card (strict jurisdictions). `requestId` is set while one is
 * open: show the announcement card in strict mode (the same card the phone shows before its own
 * recording), and call `report` each time someone taps their name. The watch shows "n of m
 * agreed" and enables Start when everyone has. The card is over when `requestId` goes back to
 * null: the watch cancelled, or `dismiss` was called.
 */
export function useWatchConsentRequests() {
  const [requestId, setRequestId] = useState<string | null>(null);

  useEffect(() => {
    const listeners = [
      watchService.onConsentRequested((id) => setRequestId(id)),
      watchService.onConsentCancelled((id) => setRequestId((current) => (current === id ? null : current))),
    ];
    return () => {
      listeners.forEach((l) => l.then((fn) => fn()));
    };
  }, []);

  const report = useCallback(
    (participants: readonly CardPerson[], wording?: string) => {
      if (requestId) void watchService.consentProgress(requestId, participants, wording);
    },
    [requestId],
  );

  const dismiss = useCallback(() => setRequestId(null), []);

  return { requestId, report, dismiss };
}
