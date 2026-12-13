import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useCallback, useEffect, useRef, useState } from 'react';
import { classifyCloudError, type CloudErrorKind, type CloudStatus } from '@/lib/cloudState';

export { classifyCloudError };
export type { CloudErrorKind, CloudStatus };

/**
 * Skjald Cloud: typed wrappers for the core's `api_cloud_*` commands (Rust, `cloud_processing`
 * and the cloud client). Nothing here talks to the service directly. People never type a URL or
 * a token: they sign in (Apple, or an emailed code) against the address the build was made with
 * (`SKJALD_CLOUD_URL`). The one exception is "Your own server" (`ENABLE_OWN_SERVER`, off), where a customer's IT gives
 * a server address and an app key. See cloud/docs/contract-v3.md.
 *
 * For internal testing there is a developer panel on the Skjald Cloud page (`CloudDevPanel`)
 * that points the app at another service and can use a beta key. It is shown when the build was
 * made with `NEXT_PUBLIC_SKJALD_CLOUD_DEV=1`, or when `localStorage['skjald.cloud-dev']` is set
 * (any value), and is otherwise invisible.
 */

const DEV_KEY = 'skjald.cloud-dev';

/** The developer flag in localStorage, or null. */
export function cloudDevOverride(): Record<string, unknown> | null {
  try {
    const raw = window.localStorage.getItem(DEV_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    return typeof parsed === 'object' && parsed !== null ? (parsed as Record<string, unknown>) : {};
  } catch {
    return null;
  }
}

/** Whether the developer panel is shown (see the note at the top). */
export function cloudDevEnabled(): boolean {
  return process.env.NEXT_PUBLIC_SKJALD_CLOUD_DEV === '1' || cloudDevOverride() !== null;
}

/** Errors from Tauri commands arrive as strings; make any rejection a message. */
export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

/** What the service says after "Delete my cloud account". */
export interface DeleteAccountResult {
  serviceDeleted: boolean;
  message: string | null;
}

export interface EntitlementResult {
  tier: string | null;
  expiresAt: string | null;
}

export const cloudService = {
  /** Developer panel: where the app talks to. A different address signs out (a token belongs to its service). */
  setServiceUrl: (url: string) => invoke<CloudStatus>('api_set_cloud_service_url', { url }),
  /** Developer panel: use a beta key (no account, no plan or quota) at this address. */
  setConnection: (url: string, token: string) => invoke<void>('api_set_cloud_connection', { url, token }),
  /** Developer panel: forget the address and the token on this device (nothing is deleted on the service). */
  clearConnection: () => invoke<void>('api_clear_cloud_connection'),
  status: () => invoke<CloudStatus>('api_cloud_status'),
  /** iPhone and iPad only: the core errors elsewhere. */
  signInWithApple: () => invoke<CloudStatus>('api_cloud_sign_in_apple'),
  /** Every platform: Google's consent screen in the browser (the web sheet on iPhone and iPad), then the service. */
  signInWithGoogle: () => invoke<CloudStatus>('api_cloud_sign_in_google'),
  /** Sends a 6-digit code to the address. The service answers the same whether or not the address exists. */
  emailStart: (email: string) => invoke<void>('api_cloud_email_start', { email }),
  emailVerify: (email: string, code: string) => invoke<CloudStatus>('api_cloud_email_verify', { email, code }),
  /** Developer panel, local services started with DEV_LOGIN=1 only. */
  devSignIn: (email: string) => invoke<CloudStatus>('api_cloud_dev_sign_in', { email }),
  signOut: () => invoke<void>('api_cloud_sign_out'),
  /** Erases the service's copy of the account and forgets the session here. Nothing on the device is deleted. */
  deleteAccount: () => invoke<DeleteAccountResult>('api_cloud_delete_account'),
  /** Hands StoreKit's signed transaction (JWS) to the core, which binds it to the signed-in account. */
  registerEntitlement: (signedTransaction: string) =>
    invoke<EntitlementResult>('api_cloud_register_entitlement', { signedTransaction }),
  /** Cancels a running cloud job for this meeting (the recording is kept). */
  cancelJob: (meetingId: string) => invoke<void>('api_cloud_cancel_job', { meetingId }),
  /** Picks up jobs that finished while the app was away. Cheap; safe to call often. */
  resumePending: () => invoke<void>('api_cloud_resume_pending'),
};

const POLL_MS = 60_000;

export interface CloudStatusController {
  status: CloudStatus | null;
  /** The last read failed (offline, not connected yet). */
  error: string | null;
  refresh: () => Promise<CloudStatus | null>;
}

/**
 * Reads `api_cloud_status` on mount, every minute and when the window comes back to the
 * foreground. `enabled` false (the flag is off, or Cloud is not chosen) reads nothing.
 */
export function useCloudStatus(enabled = true): CloudStatusController {
  const [status, setStatus] = useState<CloudStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const live = useRef(true);

  const refresh = useCallback(async () => {
    try {
      const next = await cloudService.status();
      if (live.current) {
        setStatus(next);
        setError(null);
      }
      return next;
    } catch (e) {
      if (live.current) setError(errorMessage(e));
      return null;
    }
  }, []);

  useEffect(() => {
    live.current = true;
    if (!enabled) return () => void (live.current = false);
    void refresh();
    const timer = setInterval(() => void refresh(), POLL_MS);
    const onVisible = () => document.visibilityState === 'visible' && void refresh();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      live.current = false;
      clearInterval(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [enabled, refresh]);

  return { status, error, refresh };
}

/**
 * Asks the core to pick up cloud jobs that finished while the app was away, on mount and each
 * time the window returns to the foreground. Errors are ignored: it is a courtesy, never a gate.
 */
export function useCloudResume(enabled = true): void {
  useEffect(() => {
    if (!enabled) return;
    const resume = () => {
      cloudService.resumePending().catch(() => {});
    };
    resume();
    const onVisible = () => document.visibilityState === 'visible' && resume();
    document.addEventListener('visibilitychange', onVisible);
    // A silent push says a job finished while the app was away (iPhone): fetch it now.
    let unlisten: (() => void) | undefined;
    let live = true;
    listen('cloud-push-received', resume)
      .then((u) => (live ? (unlisten = u) : u()))
      .catch(() => {});
    return () => {
      live = false;
      document.removeEventListener('visibilitychange', onVisible);
      unlisten?.();
    };
  }, [enabled]);
}

/** Cloud mode now? `api_get_process_on`'s `effective === 'cloud'` (recording is record-only then). */
export function useCloudMode(): boolean {
  const [cloud, setCloud] = useState(false);
  useEffect(() => {
    let live = true;
    invoke<{ effective: string }>('api_get_process_on')
      .then((s) => live && setCloud(s.effective === 'cloud'))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  return cloud;
}

export function classifyError(error: unknown): CloudErrorKind {
  return classifyCloudError(errorMessage(error));
}
