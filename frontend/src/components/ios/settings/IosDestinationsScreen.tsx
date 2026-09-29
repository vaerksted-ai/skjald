'use client';

import React, { useCallback, useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { Zap } from 'lucide-react';
import { toast } from 'sonner';
import { Destination, sessionService } from '@/services/sessionService';
import { shortUrl } from '../session/IosSendSheet';
import { Eyebrow, IosSwitch } from '../iosUi';
import { usePresentation } from '../presentation';
import { deviceWordNow } from '@/hooks/usePlatform';

interface LocalApiStatus {
  enabled: boolean;
  running: boolean;
  port: number;
}

/**
 * The next rule for a destination's pill: none → each tag → none. Tags another
 * destination already sends for are skipped, so a tap never silently moves
 * someone else's rule (at most one rule per tag).
 */
export function nextRule(current: Destination, all: Destination[], tags: string[]): string | null {
  const taken = (tag: string) =>
    all.some((d) => d.id !== current.id && d.auto_tag && d.auto_tag.toLowerCase() === tag.toLowerCase());
  const order: (string | null)[] = [null, ...tags.filter((t) => !taken(t))];
  const at = order.findIndex((t) => (t ?? '').toLowerCase() === (current.auto_tag ?? '').toLowerCase());
  return order[(Math.max(0, at) + 1) % order.length];
}

function failureLine(d: Destination): string | null {
  const r = d.last_result;
  if (!r || r.ok) return null;
  const code = r.response_status_code ? ` · ${r.response_status_code}` : '';
  return r.status === 'pending'
    ? `Last send failed${code} · retrying for 24 h`
    : `Last send failed${code} · no more retries`;
}

/** Destinations (design handoff §12). */
export function IosDestinationsScreen({ onAdd }: { onAdd?: () => void } = {}) {
  const desk = usePresentation() === 'dialog';
  const router = useRouter();
  const [destinations, setDestinations] = useState<Destination[]>([]);
  const [tags, setTags] = useState<string[]>([]);
  const [api, setApi] = useState<LocalApiStatus | null>(null);
  const [newKey, setNewKey] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const load = useCallback(async () => {
    const [dests, tagList, status] = await Promise.all([
      sessionService.listDestinations().catch(() => []),
      sessionService.listTags().catch(() => []),
      invoke<LocalApiStatus>('api_get_local_api_status').catch(() => null),
    ]);
    setDestinations(dests);
    setTags(tagList.map((t) => t.name));
    setApi(status);
  }, []);

  useEffect(() => {
    load();
  }, [load]);

  const cycle = async (d: Destination) => {
    try {
      await invoke('api_set_destination_rule', { id: d.id, tag: nextRule(d, destinations, tags) });
      load();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
  };

  const toggleApi = async () => {
    try {
      if (api?.enabled) {
        await invoke('api_disable_local_api');
        setNewKey(null);
      } else {
        const key = await invoke<string | null>('api_enable_local_api');
        if (key) setNewKey(key);
      }
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
    }
    load();
  };

  return (
    <div className="px-5 pb-16 pt-6">
      <p className="font-serif text-[17px] leading-normal text-ink-secondary">
        Where an outcome can go when you send it. A tag can send on its own; everything else waits for a{' '}
        {desk ? 'click' : 'tap'}. Audio never travels.
      </p>

      <Eyebrow className="pb-0.5 pt-6">Webhooks</Eyebrow>
      {destinations.map((d) => {
        const failure = failureLine(d);
        const auto = d.auto_tag;
        return (
          <div key={d.id} className="border-t border-hairline py-4">
            <div className="flex items-center gap-3">
              <span
                aria-hidden
                className={`h-[9px] w-[9px] shrink-0 rounded-full ${failure ? 'bg-record' : 'bg-accent'}`}
              />
              <span className="min-w-0 flex-1">
                <span className="block text-[16px] font-semibold text-ink">{d.name}</span>
                <span
                  className={`mt-1 block font-mono text-meta ${failure ? 'text-record' : 'truncate text-ink-muted'}`}
                >
                  {failure ?? shortUrl(d.url)}
                </span>
              </span>
              <span className="shrink-0 font-mono text-meta uppercase tracking-[0.06em] text-ink-muted">
                {d.send_transcript ? 'Outcome + transcript' : 'Outcome'}
              </span>
            </div>
            <button
              type="button"
              onClick={() => cycle(d)}
              className={`ml-[21px] mt-3 flex min-h-11 items-center gap-2 rounded-full border-[1.5px] px-[13px] py-2 text-[14.5px] font-semibold ${
                auto ? 'border-ink bg-ink text-surface' : 'border-hairline text-ink-secondary'
              }`}
            >
              <Zap aria-hidden className="h-3.5 w-3.5" strokeWidth={2} />
              <span>{auto ? `Automatic for ${auto}` : 'Ask each time'}</span>
            </button>
          </div>
        );
      })}
      <button
        type="button"
        onClick={() => (onAdd ? onAdd() : router.push('/settings/destinations/new'))}
        className="flex min-h-11 w-full items-center gap-2 border-y border-hairline py-[15px] text-left text-[14.5px] font-semibold text-accent active:bg-surface-raised"
      >
        {destinations.length ? 'Add another webhook' : 'Add a webhook'}
      </button>

      <Eyebrow className="pb-0.5 pt-[26px]">Local API</Eyebrow>
      <button
        type="button"
        role="switch"
        aria-checked={!!api?.enabled}
        onClick={toggleApi}
        className="flex w-full items-center gap-4 border-y border-hairline py-[17px] text-left"
      >
        <span className="flex-1">
          <span className="block text-[16px] font-semibold text-ink">Serve sessions on this network</span>
          <span className="mt-[3px] block text-[14.5px] leading-[1.45] text-ink-secondary">
            {api?.enabled
              ? `http://127.0.0.1:${api.port} · token required · bound to loopback`
              : `Off. Nothing on this ${deviceWordNow()} answers requests.`}
          </span>
        </span>
        <IosSwitch on={!!api?.enabled} />
      </button>
      {newKey && (
        <div className="mt-3 rounded-[13px] border border-hairline bg-surface-raised px-3.5 py-3">
          <Eyebrow>Token · shown once</Eyebrow>
          <div className="mt-2 flex items-center gap-2.5">
            <span className="min-w-0 flex-1 truncate font-mono text-[13.5px] text-ink">{newKey}</span>
            <button
              type="button"
              onClick={() => {
                navigator.clipboard?.writeText(newKey).then(() => setCopied(true));
              }}
              className="min-h-11 shrink-0 text-[14px] font-semibold text-accent"
            >
              {copied ? 'Copied' : 'Copy'}
            </button>
          </div>
        </div>
      )}
      <p className="pt-[18px] text-[14.5px] leading-normal text-ink-secondary">
        Every send is a signed JSON payload with the outcome, the transcript if you allow it, and the consent record.
        The recording stays here.
      </p>
    </div>
  );
}
