import { useCallback, useEffect, useState } from 'react';
import { toast } from 'sonner';
import { Button } from './ui/button';
import { Input } from './ui/input';
import { Label } from './ui/label';
import { SettingsRow } from './settings/SettingsGroup';
import { syncService, SyncStatus } from '@/services/syncService';
import {
  requestMagicLinkOtp,
  verifyMagicLinkOtp,
  startOAuthSignIn,
  OAuthProvider,
} from '@/lib/vaerksted-auth';

type Step = 'loading' | 'enabled' | 'email' | 'otp' | 'verifying';

/**
 * "Enable sync" settings (vaerksted-auth-and-sync M3, design doc §6 steps
 * 2-3 / §7 `LocalOnly -> SyncedSingleDevice`). Fully-working path: magic-link
 * OTP (`lib/vaerksted-auth.ts`'s `requestMagicLinkOtp`/`verifyMagicLinkOtp`)
 * followed by the `enable_sync` Tauri command. Google/Microsoft OAuth
 * buttons are wired to start the flow but do not yet complete the redirect
 * back into this app -- see the TODO on `startOAuthSignIn`.
 *
 * Scope note: this only gets the device to "has a valid cert, ready to
 * sync" (M3). No meeting data is transmitted here or anywhere yet -- that's
 * the not-yet-built vaerksted-sync relay (M4).
 */
export function SyncSettings() {
  const [step, setStep] = useState<Step>('loading');
  const [status, setStatus] = useState<SyncStatus | null>(null);
  const [email, setEmail] = useState('');
  const [code, setCode] = useState('');
  const [sendingOtp, setSendingOtp] = useState(false);
  const [oauthLoading, setOauthLoading] = useState<OAuthProvider | null>(null);

  const loadStatus = useCallback(async () => {
    try {
      const data = await syncService.getStatus();
      setStatus(data);
      setStep(data.enabled ? 'enabled' : 'email');
    } catch (err) {
      console.error('Error loading sync status:', err);
      toast.error('Failed to load sync status');
      setStep('email');
    }
  }, []);

  useEffect(() => {
    loadStatus();
  }, [loadStatus]);

  const handleSendCode = async () => {
    const trimmed = email.trim();
    if (!trimmed) {
      toast.error('Enter an email address');
      return;
    }
    setSendingOtp(true);
    try {
      const { error } = await requestMagicLinkOtp(trimmed);
      if (error) {
        toast.error(`Failed to send code: ${error}`);
        return;
      }
      toast.success(`Code sent to ${trimmed}`);
      setStep('otp');
    } catch (err) {
      console.error('Error requesting sync OTP:', err);
      toast.error('Failed to send sign-in code');
    } finally {
      setSendingOtp(false);
    }
  };

  const handleVerifyCode = async () => {
    const trimmed = code.trim();
    if (!trimmed) {
      toast.error('Enter the code from your email');
      return;
    }
    setStep('verifying');
    try {
      const result = await verifyMagicLinkOtp(email.trim(), trimmed);
      if (!result.ok) {
        toast.error(`Invalid code: ${result.error}`);
        setStep('otp');
        return;
      }

      const newStatus = await syncService.enableSync(result.accessToken, result.refreshToken);
      setStatus(newStatus);
      setStep('enabled');
      toast.success('Sync enabled');
    } catch (err) {
      console.error('Error enabling sync:', err);
      toast.error(`Failed to enable sync: ${err}`);
      setStep('otp');
    }
  };

  const handleOAuth = async (provider: OAuthProvider) => {
    setOauthLoading(provider);
    try {
      const { error } = await startOAuthSignIn(provider);
      if (error) {
        toast.error(`Failed to start sign-in: ${error}`);
      }
    } catch (err) {
      console.error(`Error starting ${provider} sign-in:`, err);
      toast.error('Failed to start sign-in');
    } finally {
      setOauthLoading(null);
    }
  };

  if (step === 'loading') {
    return <p className="text-sm text-muted-foreground">Loading sync status...</p>;
  }

  if (step === 'enabled' && status) {
    return (
      <SettingsRow
        title="Sync enabled"
        description={
          status.email
            ? `This device is registered under ${status.email}. Meeting sync (pushing/pulling data to other devices) isn't live yet -- this only proves the device is authenticated and ready.`
            : "This device is registered and ready to sync. Meeting sync (pushing/pulling data to other devices) isn't live yet -- this only proves the device is authenticated and ready."
        }
        control={
          <span className="rounded-full bg-green-50 px-3 py-1 text-xs font-medium text-green-700">
            Enabled
          </span>
        }
      />
    );
  }

  return (
    <div className="space-y-4 pb-6">
      <p className="text-sm text-muted-foreground">
        Enable sync to link this device to a vaerksted identity. Meetings stay local-only until
        vaerksted-sync (a later release) actually relays data between devices -- this step only
        proves your device and identity, it does not transmit any meeting content.
      </p>

      {step === 'email' && (
        <div className="space-y-3">
          <div>
            <Label htmlFor="sync-email" className="mb-1 block">
              Email
            </Label>
            <div className="flex gap-2">
              <Input
                id="sync-email"
                type="email"
                placeholder="you@example.com"
                value={email}
                onChange={(e) => setEmail(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && handleSendCode()}
              />
              <Button type="button" onClick={handleSendCode} disabled={sendingOtp}>
                {sendingOtp ? 'Sending...' : 'Send code'}
              </Button>
            </div>
          </div>

          <div className="flex items-center gap-3">
            <div className="h-px flex-1 bg-border" />
            <span className="text-xs text-muted-foreground">or</span>
            <div className="h-px flex-1 bg-border" />
          </div>

          <div className="flex gap-2">
            <Button
              type="button"
              variant="outline"
              className="flex-1"
              disabled={oauthLoading !== null}
              onClick={() => handleOAuth('google')}
            >
              {oauthLoading === 'google' ? 'Opening...' : 'Continue with Google'}
            </Button>
            <Button
              type="button"
              variant="outline"
              className="flex-1"
              disabled={oauthLoading !== null}
              onClick={() => handleOAuth('azure')}
            >
              {oauthLoading === 'azure' ? 'Opening...' : 'Continue with Microsoft'}
            </Button>
          </div>
        </div>
      )}

      {(step === 'otp' || step === 'verifying') && (
        <div className="space-y-3">
          <div>
            <Label htmlFor="sync-otp" className="mb-1 block">
              6-digit code
            </Label>
            <p className="mb-2 text-xs text-muted-foreground">Sent to {email.trim()}</p>
            <div className="flex gap-2">
              <Input
                id="sync-otp"
                inputMode="numeric"
                placeholder="123456"
                value={code}
                onChange={(e) => setCode(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && handleVerifyCode()}
                disabled={step === 'verifying'}
              />
              <Button type="button" onClick={handleVerifyCode} disabled={step === 'verifying'}>
                {step === 'verifying' ? 'Verifying...' : 'Verify'}
              </Button>
            </div>
          </div>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={step === 'verifying'}
            onClick={() => {
              setStep('email');
              setCode('');
            }}
          >
            Use a different email
          </Button>
        </div>
      )}
    </div>
  );
}
