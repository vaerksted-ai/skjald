'use client';

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { deviceWordNow } from '@/hooks/usePlatform';
import { cn } from '@/lib/utils';
import { shortUrl } from '../session/shareState';
import { InputRow, RowButton, SettingsCard, SettingsRow, SwitchRow, ValueRow } from './rows';
import { SettingsDialog } from './rows/SettingsDialog';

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

function NewWebhookForm({
  initialName,
  onDone,
  onCancel,
}: {
  initialName: string;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [name, setName] = useState(initialName);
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
  const canSave = passed && !saving && !!name.trim();

  const save = async () => {
    if (!canSave) return;
    setSaving(true);
    try {
      await invoke('api_create_destination', {
        name,
        url: url.trim(),
        secret,
        sendTranscript: transcript,
        sendConsent: consent,
      });
      onDone();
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
    <div>
      <SettingsCard className="mb-4">
        <InputRow title="Name" value={name} onChange={edit(setName)} placeholder="Zapier, n8n, your own server" />
        <InputRow title="URL" type="url" mono value={url} onChange={edit(setUrl)} placeholder="https://" />
        <SettingsRow
          title="Signing secret"
          description={
            <>
              Every payload carries an HMAC-SHA256 signature in <span className="font-mono">X-Skjald-Signature</span>.
              Generated here, shown once.
            </>
          }
          control={
            <RowButton
              onClick={() =>
                navigator.clipboard
                  ?.writeText(secret)
                  .then(() => setCopied(true))
                  .catch(() => toast.error('Failed to copy the secret'))
              }
              disabled={!secret}
            >
              {copied ? 'Copied' : 'Copy'}
            </RowButton>
          }
        >
          <div className="mt-2 truncate font-mono text-[0.75rem] text-ink-muted">{maskedSecret(secret)}</div>
        </SettingsRow>
      </SettingsCard>

      <SettingsCard title="What goes over" className="mb-4">
        <SwitchRow title="The outcome" description="Summary, decisions, actions, your notes. Always on." checked disabled />
        <SwitchRow
          title="Full transcript"
          description="Every line with speaker and timestamp."
          checked={transcript}
          onCheckedChange={edit(setTranscript)}
        />
        <SwitchRow
          title="Consent record"
          description="Who was told, when, in which language."
          checked={consent}
          onCheckedChange={edit(setConsent)}
        />
        <ValueRow
          title="The recording"
          description={`Never. Audio does not leave the ${deviceWordNow()} by webhook.`}
          value="Locked"
        />
      </SettingsCard>

      <button
        type="button"
        onClick={runTest}
        disabled={!url.trim() || test.kind === 'busy'}
        className={cn(
          'flex min-h-12 w-full items-center justify-center gap-2.5 rounded-field border-[1.5px] px-3.5 py-3 text-[0.9375rem] font-semibold transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50',
          passed ? 'border-accent bg-accent-soft text-accent' : 'border-hairline text-ink hover:border-ink-muted',
        )}
      >
        {test.kind === 'busy' && (
          <span className="h-3.5 w-3.5 animate-spin rounded-full border-[2.2px] border-ink-muted border-r-transparent motion-reduce:animate-none" />
        )}
        <span>{testLabel}</span>
      </button>
      {test.kind === 'done' && (
        <div
          role="status"
          className={cn(
            'mt-2.5 rounded-[13px] border border-hairline px-3.5 py-3 font-mono text-meta leading-[1.6]',
            passed ? 'text-ink-secondary' : 'text-signal',
          )}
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

      <div className="mt-4 flex gap-2.5">
        <button
          type="button"
          onClick={onCancel}
          className="min-h-12 py-2 shrink-0 rounded-field border-[0.5px] border-ink/20 bg-lift/70 px-5 text-[0.9375rem] font-semibold text-ink transition-colors hover:bg-paper focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          Cancel
        </button>
        <button
          type="button"
          onClick={save}
          disabled={!canSave}
          className="min-h-12 py-2 min-w-0 flex-1 rounded-field bg-ink text-[0.9688rem] font-semibold text-paper transition-colors hover:bg-ink-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-paper disabled:opacity-40"
        >
          Save destination
        </button>
      </div>
    </div>
  );
}

/**
 * New webhook (design handoff §13): a centred card on every device. The signing secret is
 * generated here and shown once; "Save destination" stays disabled until a test payload passes,
 * and any change to what would be sent asks for a fresh test. `initialName` prefills the name
 * ("Maskin", from Connections).
 */
export function NewWebhookDialog({
  open,
  onOpenChange,
  initialName = '',
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialName?: string;
  onSaved: () => void;
}) {
  return (
    <SettingsDialog
      open={open}
      onOpenChange={onOpenChange}
      title="New webhook"
      description="Name, URL, signing secret, a test payload before it can be saved."
    >
      <NewWebhookForm
        initialName={initialName}
        onCancel={() => onOpenChange(false)}
        onDone={() => {
          onOpenChange(false);
          onSaved();
        }}
      />
    </SettingsDialog>
  );
}
