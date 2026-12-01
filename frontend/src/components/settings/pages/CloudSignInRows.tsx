'use client';

import { useState } from 'react';
import { toast } from 'sonner';
import {
  AUTH_ERROR_COPY,
  appleSignInAvailable,
  classifyAuthError,
  looksLikeEmail,
  sanitizeCode,
} from '@/lib/cloudState';
import { cloudService, errorMessage, type CloudStatusController } from '@/services/cloudService';
import type { DeviceKind } from '@/hooks/usePlatform';
import { ButtonRow, InputRow, RowButton, SettingsNote, SettingsRow } from '../rows';

/**
 * Settings > Skjald Cloud while signed out (contract-v3): "Sign in with Apple" on iPhone and iPad,
 * "Sign in with Google" and "Email me a code" everywhere: the address, "Check your email", the 6-digit code, signed in.
 * Rows only; the caller puts them in a card. `onSignedIn` runs once the core reports a session.
 * Errors are said in words (`AUTH_ERROR_COPY`) and never clear what was typed.
 */
export function CloudSignInRows({
  cloud,
  device,
  onSignedIn,
}: {
  cloud: CloudStatusController;
  device: DeviceKind;
  onSignedIn?: () => void;
}) {
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [step, setStep] = useState<'email' | 'code'>('email');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const finish = async () => {
    await cloud.refresh();
    onSignedIn?.();
  };

  const run = async (work: () => Promise<void>) => {
    setBusy(true);
    setProblem(null);
    try {
      await work();
    } catch (e) {
      const message = errorMessage(e);
      console.warn('[cloud] sign-in step failed:', message);
      setProblem(AUTH_ERROR_COPY[classifyAuthError(message)]);
    } finally {
      setBusy(false);
    }
  };

  const sendCode = () =>
    run(async () => {
      if (!looksLikeEmail(email)) {
        setProblem(AUTH_ERROR_COPY.bad_email);
        return;
      }
      await cloudService.emailStart(email.trim());
      setCode('');
      setStep('code');
    });

  const verify = () =>
    run(async () => {
      await cloudService.emailVerify(email.trim(), code);
      await finish();
    });

  const apple = () =>
    run(async () => {
      try {
        await cloudService.signInWithApple();
      } catch (e) {
        // Backing out of Apple's sheet is not a failure worth a message.
        if (/cancel/i.test(errorMessage(e))) return;
        throw e;
      }
      await finish();
    });

  const google = () =>
    run(async () => {
      try {
        await cloudService.signInWithGoogle();
      } catch (e) {
        // Closing the browser tab or the web sheet is not a failure worth a message.
        if (/cancel|timed out/i.test(errorMessage(e))) return;
        throw e;
      }
      await finish();
    });

  return (
    <>
      {appleSignInAvailable(device) && (
        <ButtonRow
          title="Sign in with Apple"
          description="Uses your Apple ID. Skjald can keep your email private."
          actionLabel={busy ? 'Working…' : 'Sign in with Apple'}
          disabled={busy}
          onAction={() => void apple()}
        />
      )}
      <ButtonRow
        title="Sign in with Google"
        description="Uses your Google account. Skjald only sees your email address."
        actionLabel={busy ? 'Working…' : 'Sign in with Google'}
        disabled={busy}
        onAction={() => void google()}
      />
      {step === 'email' ? (
        <InputRow
          title="Email me a code"
          description="No password. We send a 6-digit code to this address."
          value={email}
          onChange={setEmail}
          placeholder="you@example.com"
          type="email"
          disabled={busy}
          onEnter={() => void sendCode()}
          action={{ label: busy ? 'Sending…' : 'Send code', onClick: () => void sendCode(), disabled: busy || !email.trim() }}
        />
      ) : (
        <>
          <InputRow
            title="Check your email"
            description={`We sent a 6-digit code to ${email.trim()}. It works for 10 minutes.`}
            value={code}
            onChange={(v) => setCode(sanitizeCode(v))}
            placeholder="123456"
            mono
            disabled={busy}
            onEnter={() => code.length === 6 && void verify()}
            action={{ label: busy ? 'Checking…' : 'Sign in', onClick: () => void verify(), disabled: busy || code.length !== 6 }}
          />
          <SettingsRow
            title="Wrong address, or no email?"
            control={
              <RowButton
                onClick={() => {
                  setStep('email');
                  setProblem(null);
                }}
                disabled={busy}
              >
                Start over
              </RowButton>
            }
          />
        </>
      )}
      {problem && (
        <div className="py-3">
          <SettingsNote className="text-pink">{problem}</SettingsNote>
        </div>
      )}
    </>
  );
}

/** For a toast after a sign-in started elsewhere (the Process on page). */
export function signedInToast() {
  toast.success('Signed in to Skjald Cloud.');
}
