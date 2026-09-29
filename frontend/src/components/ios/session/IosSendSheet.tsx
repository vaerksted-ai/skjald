'use client';

import React, { useEffect, useState } from 'react';
import { format } from 'date-fns';
import { Check, ChevronRight, TriangleAlert } from 'lucide-react';
import { Delivery, Destination, sessionService } from '@/services/sessionService';
import { IosSheet } from '../IosSheet';
import { usePresentation } from '../presentation';
import { deviceWordNow } from '@/hooks/usePlatform';

type Step =
  | { kind: 'pick' }
  | { kind: 'sending'; name: string }
  | { kind: 'done'; name: string; delivery: Delivery; withTranscript: boolean }
  | { kind: 'failed'; name: string; url: string; delivery: Delivery };

const REASONS: Record<number, string> = {
  400: 'Bad Request',
  401: 'Unauthorized',
  403: 'Forbidden',
  404: 'Not Found',
  408: 'Request Timeout',
  410: 'Gone',
  413: 'Payload Too Large',
  422: 'Unprocessable Entity',
  429: 'Too Many Requests',
  500: 'Internal Server Error',
  502: 'Bad Gateway',
  503: 'Service Unavailable',
  504: 'Gateway Timeout',
};

/** "hooks.pipedrive.com/v1/…/skjald" - host, first and last path segment. */
export function shortUrl(url: string): string {
  try {
    const u = new URL(url);
    const parts = u.pathname.split('/').filter(Boolean);
    if (parts.length === 0) return u.host;
    if (parts.length <= 2) return `${u.host}/${parts.join('/')}`;
    return `${u.host}/${parts[0]}/…/${parts[parts.length - 1]}`;
  } catch {
    return url;
  }
}

/** "OUTCOME · AUTOMATIC FOR ROADMAP" / "OUTCOME + TRANSCRIPT · hooks.pipedrive.com/…" (uppercased by style). */
function destinationSub(d: Destination, tag: string | null): string {
  const what = d.send_transcript ? 'Outcome + transcript' : 'Outcome';
  const automatic = !!tag && !!d.auto_tag && d.auto_tag.toLowerCase() === tag.toLowerCase();
  return `${what} · ${automatic ? `automatic for ${tag}` : shortUrl(d.url)}`;
}

const primary = 'rounded-field bg-ink p-4 text-[15.5px] font-semibold text-surface active:opacity-90';
const secondary =
  'rounded-field border-[1.5px] border-hairline p-3.5 text-[15px] font-semibold text-ink active:border-ink-muted active:bg-surface-raised';

/**
 * Send the outcome (design prototype): pick a destination, then done or
 * failed. A failed send keeps retrying in the background (24 h); "Retry now"
 * tries at once.
 */
export function IosSendSheet({
  open,
  meetingId,
  tag,
  onClose,
  onDone,
  onShareFile,
  sendTo = null,
}: {
  open: boolean;
  meetingId: string | null;
  tag: string | null;
  /** Send straight to this destination id (⌘↩, "send to default") instead of asking. */
  sendTo?: string | null;
  onClose: () => void;
  /** "Done" after a successful send (back to Home). */
  onDone: () => void;
  /** "Share as a file" (Export). */
  onShareFile: () => void;
}) {
  const dialog = usePresentation() === 'dialog';
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [step, setStep] = useState<Step>({ kind: 'pick' });

  useEffect(() => {
    if (!open) return;
    setStep({ kind: 'pick' });
    sessionService
      .listDestinations()
      .then((list) => {
        const enabled = list.filter((d) => d.enabled);
        setDestinations(enabled);
        const direct = sendTo ? enabled.find((d) => d.id === sendTo) : undefined;
        if (direct) send(direct);
      })
      .catch(console.error);
    // `send` is recreated each render; only a new opening should send.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, sendTo]);

  const settle = (d: Destination, delivery: Delivery) => {
    if (delivery.status === 'success') {
      setStep({ kind: 'done', name: d.name, delivery, withTranscript: d.send_transcript });
    } else {
      setStep({ kind: 'failed', name: d.name, url: d.url, delivery });
    }
  };

  const send = async (d: Destination) => {
    if (!meetingId) return;
    setStep({ kind: 'sending', name: d.name });
    try {
      settle(d, await sessionService.sendOutcome(meetingId, d.id));
    } catch (error) {
      setStep({
        kind: 'failed',
        name: d.name,
        url: d.url,
        delivery: {
          id: '',
          webhook_id: d.id,
          event_type: '',
          status: 'failed',
          attempt_count: 0,
          max_attempts: 48,
          last_error: error instanceof Error ? error.message : String(error),
          response_status_code: null,
          updated_at: new Date().toISOString(),
          delivered_at: null,
          meeting_id: meetingId,
        },
      });
    }
  };

  const retryNow = async () => {
    if (step.kind !== 'failed' || !meetingId || !step.delivery.id) return;
    const { delivery, name, url } = step;
    setStep({ kind: 'sending', name });
    await sessionService.retryDelivery(delivery.id).catch(console.error);
    for (let i = 0; i < 60; i++) {
      await new Promise((r) => setTimeout(r, 250));
      const latest = (await sessionService.listSends(meetingId)).find((d) => d.id === delivery.id);
      if (latest && (latest.attempt_count > delivery.attempt_count || latest.status === 'success')) {
        const dest = destinations.find((x) => x.id === latest.webhook_id);
        if (dest) settle(dest, latest);
        else setStep({ kind: 'failed', name, url, delivery: latest });
        return;
      }
    }
    setStep({ kind: 'failed', name, url, delivery });
  };

  return (
    <IosSheet open={open} onClose={onClose} label="Send the outcome">
      {(step.kind === 'pick' || step.kind === 'sending') && (
        <>
          <h2 className="text-[21px] font-bold tracking-[-0.025em] text-ink">Send the outcome</h2>
          <p className="mt-1.5 text-[14px] leading-normal text-ink-secondary">
            Summary, decisions, actions and your notes. The recording stays on this {deviceWordNow()}.
          </p>
          <div className="mt-3.5 flex flex-col">
            {destinations.map((d) => (
              <button
                key={d.id}
                type="button"
                disabled={step.kind === 'sending'}
                onClick={() => send(d)}
                className="flex w-full items-center gap-3 border-t border-hairline py-[15px] text-left transition-colors active:bg-surface-raised disabled:opacity-60"
              >
                <span className="min-w-0 flex-1">
                  <span className="block text-[16px] font-semibold text-ink">
                    {step.kind === 'sending' && step.name === d.name ? `Sending to ${d.name}…` : d.name}
                  </span>
                  <span className="mt-1 block truncate font-mono text-meta uppercase text-ink-muted">
                    {destinationSub(d, tag)}
                  </span>
                </span>
                <ChevronRight aria-hidden className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={2} />
              </button>
            ))}
            <button
              type="button"
              onClick={onShareFile}
              className="flex w-full items-center gap-3 border-y border-hairline py-[15px] text-left transition-colors active:bg-surface-raised"
            >
              <span className="min-w-0 flex-1">
                <span className="block text-[16px] font-semibold text-ink">
                  {dialog ? 'Export as a file' : 'Share as a file'}
                </span>
                <span className="mt-1 block font-mono text-meta uppercase text-ink-muted">
                  PDF · Word · Markdown · Email
                </span>
              </span>
              <ChevronRight aria-hidden className="h-4 w-4 shrink-0 text-ink-muted" strokeWidth={2} />
            </button>
          </div>
        </>
      )}

      {step.kind === 'done' && (
        <>
          <div className="flex items-center gap-[9px] font-mono text-meta uppercase tracking-[0.14em] text-accent">
            <Check aria-hidden className="h-3.5 w-3.5" strokeWidth={2.6} />
            <span>Sent to {step.name}</span>
          </div>
          <h2 className="mt-3.5 text-[25px] font-bold leading-[1.15] tracking-[-0.03em] text-ink">
            The outcome went over.
          </h2>
          <p className="mt-3 font-serif text-[17px] leading-normal text-ink-secondary">
            One signed payload, received at{' '}
            {format(new Date(step.delivery.delivered_at ?? step.delivery.updated_at), 'HH:mm')}.{' '}
            {step.withTranscript
              ? `The recording stayed on this ${deviceWordNow()}.`
              : `The recording and the transcript stayed on this ${deviceWordNow()}.`}
          </p>
          <div className="mt-6 flex flex-col gap-2.5">
            <button type="button" onClick={onClose} className={primary}>
              Back to the outcome
            </button>
            {/* iPad/Mac: the session stays beside the timeline, so there is no Home to go back to. */}
            {!dialog && (
              <button type="button" onClick={onDone} className={secondary}>
                Done
              </button>
            )}
          </div>
        </>
      )}

      {step.kind === 'failed' && (
        <>
          <div className="flex items-center gap-[9px] font-mono text-meta uppercase tracking-[0.14em] text-record">
            <TriangleAlert aria-hidden className="h-3.5 w-3.5" strokeWidth={2.2} />
            <span>Not delivered · {step.name}</span>
          </div>
          <h2 className="mt-3.5 text-[25px] font-bold leading-[1.15] tracking-[-0.03em] text-ink">
            {step.delivery.response_status_code
              ? `The endpoint answered ${step.delivery.response_status_code}.`
              : 'The endpoint did not answer.'}
          </h2>
          <p className="mt-3 font-serif text-[17px] leading-normal text-ink-secondary">
            Nothing was lost. Skjald keeps the signed payload on this {deviceWordNow()} and retries every few minutes for 24 hours,
            then asks you.
          </p>
          <div className="mt-4 rounded-[13px] border border-hairline px-3.5 py-3 font-mono text-meta leading-[1.6] text-ink-secondary">
            POST {shortUrl(step.url)}
            <br />
            {step.delivery.response_status_code
              ? `${step.delivery.response_status_code} ${REASONS[step.delivery.response_status_code] ?? ''}`.trim()
              : (step.delivery.last_error ?? 'No answer')}{' '}
            · {format(new Date(step.delivery.updated_at), 'HH:mm:ss')} · attempt{' '}
            {Math.max(1, step.delivery.attempt_count)} of {step.delivery.max_attempts}
          </div>
          <div className={`mt-[22px] flex gap-2.5 ${dialog ? '' : 'flex-col'}`}>
            <button
              type="button"
              onClick={retryNow}
              disabled={!step.delivery.id}
              className={`${primary} flex-1 disabled:opacity-50`}
            >
              Retry now
            </button>
            <button type="button" onClick={onClose} className={`${secondary} ${dialog ? 'px-5' : ''}`}>
              Let it retry
            </button>
          </div>
        </>
      )}
    </IosSheet>
  );
}
