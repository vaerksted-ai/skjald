'use client';

import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import { planServiceFor, type CloudFeature, type PlanService, type PlanState } from '@/services/planService';
import { SETTINGS_FLAGS } from '../model';
import type { PaywallSource } from '../plan';
import { PaywallDialog } from './PaywallDialog';

/**
 * The plan and the paywall for Settings. With Skjald Cloud off there is no
 * service: `plan` stays null, every action resolves to false without doing
 * anything, the paywall cannot open and its dialog is never rendered.
 */

export interface PlanController {
  /** Null while Skjald Cloud is off, and until the service has answered. */
  plan: PlanState | null;
  /** Each resolves to whether the service accepted it. */
  startCloud: () => Promise<boolean>;
  cancelCloud: () => Promise<boolean>;
  setFeature: (key: CloudFeature, on: boolean) => Promise<boolean>;
  setCapAtLimit: (on: boolean) => Promise<boolean>;
}

export interface PaywallController {
  /**
   * Opens the paywall, for the plan page or a cloud-only feature that asks for
   * Cloud. It only ever offers; nothing on the device waits on the answer.
   * Does nothing while Skjald Cloud is off.
   */
  open: (source: PaywallSource) => void;
}

const PlanContext = createContext<PlanController | null>(null);
const PaywallContext = createContext<PaywallController | null>(null);

export function PlanProvider({ children }: { children: React.ReactNode }) {
  const service = useMemo<PlanService | null>(() => planServiceFor(SETTINGS_FLAGS), []);
  const [plan, setPlan] = useState<PlanState | null>(null);
  const [paywall, setPaywall] = useState<{ open: boolean; source: PaywallSource }>({ open: false, source: 'plan' });

  useEffect(() => {
    if (!service) return;
    let live = true;
    service
      .getPlan()
      .then((state) => live && setPlan(state))
      .catch((error: unknown) => console.error('[plan] could not read the plan', error));
    return () => {
      live = false;
    };
  }, [service]);

  const run = useCallback(
    async (call: (s: PlanService) => Promise<PlanState>): Promise<boolean> => {
      if (!service) return false;
      try {
        setPlan(await call(service));
        return true;
      } catch (error) {
        console.error('[plan] the plan service refused', error);
        return false;
      }
    },
    [service],
  );

  const controller = useMemo<PlanController>(
    () => ({
      plan,
      startCloud: () => run((s) => s.startCloud()),
      cancelCloud: () => run((s) => s.cancelCloud()),
      setFeature: (key, on) => run((s) => s.setFeature(key, on)),
      setCapAtLimit: (on) => run((s) => s.setCapAtLimit(on)),
    }),
    [plan, run],
  );

  const paywallController = useMemo<PaywallController>(
    () => ({
      open: (source) => {
        if (service) setPaywall({ open: true, source });
      },
    }),
    [service],
  );

  return (
    <PlanContext.Provider value={controller}>
      <PaywallContext.Provider value={paywallController}>
        {children}
        {service && (
          <PaywallDialog
            open={paywall.open}
            source={paywall.source}
            onOpenChange={(open) => setPaywall((p) => ({ ...p, open }))}
            onStart={controller.startCloud}
          />
        )}
      </PaywallContext.Provider>
    </PlanContext.Provider>
  );
}

/** The plan and what can change it. Only valid under SettingsRouter's PlanProvider. */
export function usePlan(): PlanController {
  const controller = useContext(PlanContext);
  if (!controller) throw new Error('usePlan must be used inside PlanProvider');
  return controller;
}

/** Opens the paywall. Only valid under SettingsRouter's PlanProvider. */
export function usePaywall(): PaywallController {
  const controller = useContext(PaywallContext);
  if (!controller) throw new Error('usePaywall must be used inside PlanProvider');
  return controller;
}
