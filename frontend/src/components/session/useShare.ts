import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Destination, sessionService } from '@/services/sessionService';
import { outcomeText } from './outcomeView';
import { sendToast } from './sendToast';
import {
  COPY_TOAST,
  FileFormat,
  MAIL_TOAST,
  SendRow,
  deliveryMessage,
  exportToast,
  offersAddDestination,
  sendRows,
  sendingMessage,
} from './shareState';

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** The outcome on the clipboard, as plain text. */
export async function copyOutcome(meetingId: string) {
  const session = await sessionService.getSession(meetingId);
  let done: number[] = [];
  try {
    done = JSON.parse(localStorage.getItem(`skjald.actions-done.${meetingId}`) ?? '[]');
  } catch {
    // Ticks are a per-device convenience; copy without them.
  }
  await navigator.clipboard.writeText(outcomeText(session, done));
}

async function saveFile(meetingId: string, format: FileFormat) {
  const include = { outcome: true, transcript: true, speakers: true, recording: false };
  const files = await invoke<string[]>('api_export_session', { meetingId, format, include });
  const saved = await invoke<string[]>('export_deliver', { files });
  return exportToast(saved.length);
}

/**
 * Sends one row. Every path ends in a toast: the popover has closed by the time a
 * webhook answers. A webhook's first attempt can take a while, so the toast says
 * "Sending" until it settles; the app keeps retrying a failed one for 24 h.
 */
export async function sendRow(meetingId: string, row: SendRow): Promise<void> {
  try {
    switch (row.kind) {
      case 'mail': {
        const url = await invoke<string>('api_export_email', { meetingId });
        await invoke('open_external_url', { url });
        sendToast(MAIL_TOAST);
        return;
      }
      case 'pdf':
      case 'docx':
        sendToast(await saveFile(meetingId, row.kind));
        return;
      case 'copy':
        await copyOutcome(meetingId);
        sendToast(COPY_TOAST);
        return;
      case 'destination': {
        if (!row.destination) return;
        sendToast(sendingMessage(row), 'pending');
        const delivery = await sessionService.sendOutcome(meetingId, row.destination.id);
        const result = deliveryMessage(delivery, row.label);
        sendToast(result.text, result.ok ? 'ok' : 'problem');
        return;
      }
    }
  } catch (error) {
    sendToast(`${row.label}: ${messageOf(error)}`, 'problem');
  }
}

/**
 * What the Send popover holds for one session: the rows (Mail, the configured
 * destinations, PDF, Word, Copy) and `press`, which sends and then calls `onSent`
 * so the surface can close. `sendTo` sends straight to that destination once the
 * rows have loaded (⌘↩, "send to default").
 */
export function useShare({
  meetingId,
  sendTo = null,
  onSent,
}: {
  meetingId: string;
  sendTo?: string | null;
  onSent: () => void;
}) {
  const [destinations, setDestinations] = useState<Destination[] | null>(null);
  const [hasConsent, setHasConsent] = useState(false);
  const [autoSend] = useState(sendTo);
  const onSentRef = useRef(onSent);
  onSentRef.current = onSent;

  const press = useCallback(
    (row: SendRow) => {
      onSentRef.current();
      void sendRow(meetingId, row);
    },
    [meetingId],
  );

  useEffect(() => {
    let cancelled = false;
    (async () => {
      const [list, extras] = await Promise.allSettled([
        sessionService.listDestinations(),
        invoke<{ consent: unknown | null }>('api_get_recording_extras', { meetingId }),
      ]);
      if (cancelled) return;
      const enabled = list.status === 'fulfilled' ? list.value.filter((d) => d.enabled) : [];
      if (list.status === 'rejected') sendToast(`The destinations could not be loaded: ${messageOf(list.reason)}`, 'problem');
      setDestinations(enabled);
      setHasConsent(extras.status === 'fulfilled' && !!extras.value.consent);
      const direct = autoSend ? enabled.find((d) => d.id === autoSend) : undefined;
      const row = direct ? sendRows([direct], false).find((r) => r.kind === 'destination') : undefined;
      if (row) press(row);
    })();
    return () => {
      cancelled = true;
    };
  }, [meetingId, autoSend, press]);

  const rows = destinations ? sendRows(destinations, hasConsent) : null;
  return { rows, addDestination: destinations ? offersAddDestination(destinations) : false, press };
}
