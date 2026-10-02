import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useRef, useState } from 'react';
import { classifyCloudError, type CloudErrorKind, type CloudStatus } from '@/lib/cloudState';

export { classifyCloudError };
export type { CloudErrorKind, CloudStatus };

/**
 * Skjald Cloud: typed wrappers for the core's `api_cloud_*` commands (Rust, `cloud_processing`
 * and the cloud client). Nothing here talks to the service directly. People never type a URL or
 * a token: "Connect" is automatic the first time Cloud is chosen. A developer can point the
 * core elsewhere by setting `localStorage['skjald.cloud-dev']` to JSON such as
 * `{"baseUrl":"http://localhost:8787","token":"..."}`; it is sent along with connect and is
 * otherwise invisible.
 */

const DEV_KEY = 'skjald.cloud-dev';

/** The hidden developer override, or null. */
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

/** Errors from Tauri commands arrive as strings; make any rejection a message. */
export function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export const cloudService = {
  /** Registers this install with the service (idempotent) and returns the status. */
  connect: () => {
    const dev = cloudDevOverride();
    return invoke<CloudStatus>('api_cloud_connect', dev ? { dev } : undefined);
  },
  status: () => invoke<CloudStatus>('api_cloud_status'),
  /** Hands StoreKit's signed transaction (JWS) to the core, which gives it to the service. */
  registerEntitlement: (signedTransaction: string) =>
    invoke<CloudStatus | void>('api_cloud_register_entitlement', { signedTransaction }),
  /** Forgets the connection and asks the service to delete this install's cloud data. */
  disconnect: () => invoke<void>('api_cloud_disconnect'),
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
