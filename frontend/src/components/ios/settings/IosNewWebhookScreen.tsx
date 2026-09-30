'use client';

import React, { useEffect, useState } from 'react';
import { useRouter } from 'next/navigation';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { shortUrl } from '../session/IosSendSheet';
import { Eyebrow, IosSwitch, TextField } from '../iosUi';
import { deviceWordNow } from '@/hooks/usePlatform';

interface TestResult {
  ok: boolean;
  status_code: number | null;
  status_text: string | null;
  elapsed_ms: number;
  error: string | null;
  /** Why the endpoint refused, in its own words, when it said. */
  detail: string | null;
}

type TestState = { kind: 'idle' } | { kind: 'busy' } | { kind: 'done'; result: TestResult };

/** "7f3a9c2e…b41d0c91e": enough to recognise, not to read over a shoulder. */
function maskedSecret(secret: string): string {
  return secret.length > 20 ? `${secret.slice(0, 8)}…${secret.slice(-9)}` : secret;
}

function WhatRow({
  label,
  sub,
  on,
  locked,
  onToggle,
}: {
  label: string;
  sub: string;
  on: boolean;
  locked?: boolean;
  onToggle?: () => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-disabled={locked}
      onClick={locked ? undefined : onToggle}
      className="flex w-full items-center gap-4 border-t border-hairline py-[15px] text-left"
    >
      <span className="flex-1">
        <span className="block text-[16px] font-semibold text-ink">{label}</span>
        <span className="mt-0.5 block text-[14px] leading-[1.45] text-ink-secondary">{sub}</span>
      </span>
      <IosSwitch on={on} />
    </button>
  );
}

/**
 * New webhook (design handoff §13). The signing secret is generated here and
 * shown once; "Save destination" stays disabled until a test payload passes.
 */
export function IosNewWebhookScreen({
  onDone,
  inDialog = false,
}: {
  /** Saved or cancelled; defaults to going back (iPhone route). */
  onDone?: () => void;
  /** iPad/Mac: drawn inside the settings dialog, which supplies no header. */
  inDialog?: boolean;
} = {}) {
  const router = useRouter();
  const finish = onDone ?? (() => router.back());
  const [name, setName] = useState('');
  const [url, setUrl] = useState('');
  const [secret, setSecret] = useState('');
  const [copied, setCopied] = useState(false);
  const [transcript, setTranscript] = useState(false);
  const [consent, setConsent] = useState(true);
  const [test, setTest] = useState<TestState>({ kind: 'idle' });
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    invoke<string>('api_generate_webhook_secret').then(setSecret).catch(console.error);
  }, []);

  // Anything that changes what would be sent needs a fresh test.
  const edit =
    <T,>(set: (v: T) => void) =>
    (v: T) => {
      set(v);
      setTest({ kind: 'idle' });
    };

  const runTest = async () => {
    if (test.kind === 'busy') return;
    setTest({ kind: 'busy' });
    try {
      const result = await invoke<TestResult>('api_test_destination', {
        url: url.trim(),
        secret,
        sendTranscript: transcript,
        sendConsent: consent,
      });
      setTest({ kind: 'done', result });
    } catch (e) {
      setTest({
        kind: 'done',
        result: {
          ok: false,
          status_code: null,
          status_text: null,
          elapsed_ms: 0,
          error: e instanceof Error ? e.message : String(e),
          detail: null,
        },
      });
    }
  };

  const passed = test.kind === 'done' && test.result.ok;

  const save = async () => {
    if (!passed || saving) return;
    setSaving(true);
    try {
      await invoke('api_create_destination', {
        name,
        url: url.trim(),
        secret,
        sendTranscript: transcript,
        sendConsent: consent,
      });
      finish();
    } catch (e) {
      toast.error(e instanceof Error ? e.message : String(e));
      setSaving(false);
    }
  };

  const testLabel =
    test.kind === 'busy'
      ? 'Sending a sample…'
      : passed
        ? 'Test passed · send again'
        : test.kind === 'done'
          ? 'Test failed · try again'
          : 'Send a test payload';

  return (
    <div className={inDialog ? '' : 'px-5 pb-16 pt-6'}>
      {inDialog && (
        <div className="mb-4 flex items-baseline justify-between">
          <h2 className="text-[20px] font-bold tracking-[-0.025em] text-ink">New webhook</h2>
          <button type="button" onClick={finish} className="text-[13.5px] font-semibold text-accent">
            Cancel
          </button>
        </div>
      )}
      <Eyebrow className="pb-2.5">Name</Eyebrow>
      <TextField label="Name" value={name} onChange={edit(setName)} placeholder="Zapier, n8n, your own server" />

      <Eyebrow className="pb-2.5 pt-[22px]">URL</Eyebrow>
      <TextField label="URL" value={url} onChange={edit(setUrl)} placeholder="https://" mono />

      <Eyebrow className="pb-2.5 pt-[22px]">Signing secret</Eyebrow>
      <div className="flex min-h-12 items-center gap-2.5 rounded-[13px] border border-hairline bg-surface-raised px-3.5">
        <span className="min-w-0 flex-1 truncate font-mono text-[13.5px] text-ink">{maskedSecret(secret)}</span>
        <button
          type="button"
          onClick={() => navigator.clipboard?.writeText(secret).then(() => setCopied(true))}
          className="min-h-11 shrink-0 text-[14px] font-semibold text-accent"
        >
          {copied ? 'Copied' : 'Copy'}
        </button>
      </div>
      <p className="mt-2 text-[13.5px] leading-normal text-ink-secondary">
        Every payload carries an HMAC-SHA256 signature in <span className="font-mono">X-Skjald-Signature</span>.
        Generated here, shown once.
      </p>

      <Eyebrow className="pb-0.5 pt-[26px]">What goes over</Eyebrow>
      <WhatRow label="The outcome" sub="Summary, decisions, actions, your notes. Always on." on locked />
      <WhatRow
        label="Full transcript"
        sub="Every line with speaker and timestamp."
        on={transcript}
        onToggle={() => edit(setTranscript)(!transcript)}
      />
      <WhatRow
        label="Consent record"
        sub="Who was told, when, in which language."
        on={consent}
        onToggle={() => edit(setConsent)(!consent)}
      />
      <div className="flex items-center gap-4 border-y border-hairline py-[15px]">
        <span className="flex-1">
          <span className="block text-[16px] font-semibold text-ink-muted">The recording</span>
          <span className="mt-0.5 block text-[14px] leading-[1.45] text-ink-secondary">
            Never. Audio does not leave the {deviceWordNow()} by webhook.
          </span>
        </span>
        <span className="font-mono text-[11px] uppercase tracking-[0.06em] text-ink-muted">Locked</span>
      </div>

      <button
        type="button"
        onClick={runTest}
        disabled={!url.trim()}
        className={`mt-[22px] flex w-full items-center justify-center gap-2.5 rounded-field border-[1.5px] p-3.5 text-[15px] font-semibold disabled:opacity-50 ${
          passed ? 'border-accent bg-accent/[0.06] text-accent' : 'border-hairline text-ink'
        }`}
      >
        {test.kind === 'busy' && (
          <span className="h-3.5 w-3.5 animate-spin rounded-full border-[2.2px] border-ink-muted border-r-transparent motion-reduce:animate-none" />
        )}
        <span>{testLabel}</span>
      </button>
      {test.kind === 'done' && (
        <div
          className={`mt-2.5 rounded-[13px] border border-hairline px-3.5 py-3 font-mono text-meta leading-[1.6] ${
            passed ? 'text-ink-secondary' : 'text-record'
          }`}
        >
          POST {shortUrl(url.trim())}
          <br />
          {test.result.status_code
            ? `${test.result.status_code} ${test.result.status_text ?? ''}`.trim()
            : (test.result.error ?? 'No answer')}{' '}
          · {test.result.elapsed_ms} ms · sample payload, no real session
          {test.result.detail && (
            <>
              <br />
              <span className="break-words">“{test.result.detail}”</span>
            </>
          )}
        </div>
      )}
      <button
        type="button"
        onClick={save}
        disabled={!passed || saving || !name.trim()}
        className={`mt-3 w-full rounded-field p-[17px] text-[16px] font-semibold ${
          passed && name.trim() ? 'bg-ink text-surface' : 'bg-hairline text-ink-secondary'
        }`}
      >
        Save destination
      </button>
    </div>
  );
}
