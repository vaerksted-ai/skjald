import { useCallback, useEffect, useReducer, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { Delivery, Destination, sessionService } from '@/services/sessionService';
import {
  CopyFormat,
  CopyState,
  exportToast,
  rowOf,
  rowsFromHistory,
  rowsReducer,
  unsentDelivery,
} from './shareState';

const POLL_MS = 250;
/** 60 x 250 ms: the first attempt's wait in the backend is 15 s. */
const POLL_TRIES = 60;

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Waits for a delivery's next attempt (or its success) and returns the latest
 * version, or the one it was given when none came. Stops early when `alive` turns false.
 */
async function awaitAttempt(meetingId: string, delivery: Delivery, alive: () => boolean): Promise<Delivery> {
  for (let i = 0; i < POLL_TRIES && alive(); i++) {
    await new Promise((resolve) => setTimeout(resolve, POLL_MS));
    const sends = await sessionService.listSends(meetingId).catch(() => [] as Delivery[]);
    const latest = sends.find((d) => d.id === delivery.id);
    if (latest && (latest.attempt_count > delivery.attempt_count || latest.status === 'success')) return latest;
  }
  return delivery;
}

/**
 * Everything the Share menu does for one session: the enabled destinations with
 * the state of their latest send, sending and retrying (a failed send keeps
 * retrying in the background for 24 h; a tap tries at once), and saving a copy
 * as a file or an email draft. `sendTo` sends straight to that destination once
 * the menu opens (⌘↩, "send to default"). The state lives as long as the menu is
 * open; reopening it reads the sends back from the app.
 */
export function useShare({ meetingId, sendTo = null }: { meetingId: string; sendTo?: string | null }) {
  const [destinations, setDestinations] = useState<Destination[] | null>(null);
  const [rows, dispatch] = useReducer(rowsReducer, {});
  const [names, setNamesOn] = useState(true);
  const [copy, setCopy] = useState<CopyState>(null);
  const [autoSend] = useState(sendTo);
  const alive = useRef(true);
  const latestRows = useRef(rows);
  latestRows.current = rows;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const isAlive = useCallback(() => alive.current, []);

  const send = useCallback(
    async (d: Destination) => {
      dispatch({ type: 'sending', id: d.id });
      try {
        dispatch({ type: 'settled', id: d.id, delivery: await sessionService.sendOutcome(meetingId, d.id) });
      } catch (error) {
        dispatch({ type: 'settled', id: d.id, delivery: unsentDelivery(d.id, meetingId, error, new Date()) });
      }
    },
    [meetingId],
  );

  const retry = useCallback(
    async (d: Destination, delivery: Delivery) => {
      dispatch({ type: 'sending', id: d.id });
      await sessionService.retryDelivery(delivery.id).catch(console.error);
      dispatch({ type: 'settled', id: d.id, delivery: await awaitAttempt(meetingId, delivery, isAlive) });
    },
    [meetingId, isAlive],
  );

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [list, sends] = await Promise.all([sessionService.listDestinations(), sessionService.listSends(meetingId)]);
        if (cancelled) return;
        const enabled = list.filter((d) => d.enabled);
        const initial = rowsFromHistory(enabled, sends);
        setDestinations(enabled);
        dispatch({ type: 'load', rows: initial });
        for (const d of enabled) {
          const first = sends.find((s) => s.webhook_id === d.id);
          // A send that is still on its first attempt: show it settle.
          if (initial[d.id]?.kind === 'sending' && first) {
            void awaitAttempt(meetingId, first, isAlive).then((delivery) =>
              dispatch({ type: 'settled', id: d.id, delivery }),
            );
          }
        }
        const direct = autoSend ? enabled.find((d) => d.id === autoSend) : undefined;
        if (direct && !cancelled) await send(direct);
      } catch (error) {
        if (cancelled) return;
        setDestinations([]);
        toast.error('The destinations could not be loaded', { description: messageOf(error) });
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [meetingId, autoSend, send, isAlive]);

  /** One tap sends; on a failed row it retries the stored delivery instead. */
  const press = (d: Destination) => {
    const row = rowOf(latestRows.current, d.id);
    if (row.kind === 'sending') return;
    if (row.kind === 'failed' && row.delivery.id) void retry(d, row.delivery);
    else void send(d);
  };

  const setNames = (on: boolean) => {
    setNamesOn(on);
    setCopy(null);
  };

  const saveCopy = async (format: CopyFormat) => {
    if (copy?.phase === 'busy') return;
    setCopy({ format, phase: 'busy' });
    try {
      if (format === 'mail') {
        const url = await invoke<string>('api_export_email', { meetingId });
        await invoke('open_external_url', { url });
      } else {
        const include = { outcome: true, transcript: true, speakers: names, recording: false };
        const files = await invoke<string[]>('api_export_session', { meetingId, format, include });
        const saved = await invoke<string[]>('export_deliver', { files });
        toast.success(exportToast(saved.length));
      }
      setCopy({ format, phase: 'done' });
    } catch (error) {
      setCopy(null);
      toast.error('The export could not be made', { description: messageOf(error) });
    }
  };

  return { destinations, rows, press, names, setNames, copy, saveCopy };
}
