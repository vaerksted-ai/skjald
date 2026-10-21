'use client'

import React, { createContext, useCallback, useContext, useEffect, useSyncExternalStore } from 'react';
import { toast } from 'sonner';
import { updateService } from '@/services/updateService';
import { UpdateState } from '@/lib/updateState';
import { deviceKindNow } from '@/hooks/usePlatform';

/** The app stays open for days on a Mac, so look again now and then. */
const RECHECK_MS = 4 * 60 * 60 * 1000;

interface UpdateCheckContextType {
  state: UpdateState;
  /** Look now and say so if there is nothing new (the tray's "Check for updates"). */
  checkNow: () => Promise<void>;
  /** Install the downloaded update and relaunch. */
  restart: () => Promise<void>;
  /** After a failure: download again, or look again if nothing was found. */
  retry: () => Promise<void>;
}

const UpdateCheckContext = createContext<UpdateCheckContextType | undefined>(undefined);

/**
 * Checks for updates at launch and every few hours, and downloads what it finds
 * in the background. The Mac shows the result in its title bar (`UpdateChip`);
 * other desktops get a toast with Restart once the download is done.
 */
export function UpdateCheckProvider({ children }: { children: React.ReactNode }) {
  const state = useSyncExternalStore(updateService.subscribe, updateService.getState, updateService.getState);

  const restart = useCallback(async () => {
    try {
      await updateService.restart();
    } catch (err) {
      toast.error('Update failed: ' + (err instanceof Error ? err.message : 'Unknown error'));
    }
  }, []);

  const retry = useCallback(async () => {
    if (updateService.getState().version) await updateService.download();
    else await updateService.checkForUpdates(true);
  }, []);

  const checkNow = useCallback(async () => {
    const result = await updateService.checkForUpdates(true);
    if (result === 'up-to-date') toast.success('Skjald is up to date');
    else if (result === 'error') toast.error('Could not check for updates');
  }, []);

  useEffect(() => {
    // The updater plugin is not compiled on iOS.
    const kind = deviceKindNow();
    if (kind === 'iphone' || kind === 'ipad') return;
    // A moment after launch, so it does not compete with startup.
    const first = setTimeout(() => void updateService.checkForUpdates(), 2000);
    const every = setInterval(() => void updateService.checkForUpdates(), RECHECK_MS);
    return () => {
      clearTimeout(first);
      clearInterval(every);
    };
  }, []);

  useEffect(() => {
    const onTray = () => void checkNow();
    window.addEventListener('check-updates-from-tray', onTray);
    return () => window.removeEventListener('check-updates-from-tray', onTray);
  }, [checkNow]);

  // Windows and Linux have no title-bar chip: say when it is ready.
  useEffect(() => {
    if (state.phase !== 'ready' || deviceKindNow() === 'mac') return;
    const id = toast.info(state.version ? `Skjald ${state.version} is ready to install` : 'A Skjald update is ready to install', {
      duration: Infinity,
      action: { label: 'Restart', onClick: () => void restart() },
    });
    return () => {
      toast.dismiss(id);
    };
  }, [state.phase, state.version, restart]);

  return (
    <UpdateCheckContext.Provider value={{ state, checkNow, restart, retry }}>
      {children}
    </UpdateCheckContext.Provider>
  );
}

export function useUpdateCheckContext() {
  const context = useContext(UpdateCheckContext);
  if (context === undefined) {
    throw new Error('useUpdateCheckContext must be used within UpdateCheckProvider');
  }
  return context;
}
