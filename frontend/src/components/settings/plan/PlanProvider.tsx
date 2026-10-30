'use client';

import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import {
  planEnvironmentNow,
  planServiceFor,
  type BillingKind,
  type CloudFeature,
  type CloudOffer,
  type PlanKind,
  type PlanService,
  type PlanState,
} from '@/services/planService';
import type { TierOffer } from '@/lib/cloudTiers';
import { hasCloudPlan, isEntitlementConflict } from '@/lib/cloudState';
import { cloudService } from '@/services/cloudService';
import { SETTINGS_FLAGS } from '../model';
import { processOnService } from '@/services/processOnService';
import { priceLabel, shouldResetProcessOn, type PaywallSource, type StartResult } from '../plan';
import { PaywallDialog } from './PaywallDialog';

/**
 * The plan and the paywall for Settings. With Skjald Cloud off there is no
 * service: `plan` stays null, every action does nothing, the paywall cannot
 * open, its dialog is never rendered and nothing asks the App Store anything.
 */

export interface PlanController {
  /** Null while Skjald Cloud is off, and until the service has answered. */
  plan: PlanState | null;
  /** How the plan is bought; null while Skjald Cloud is off. */
  billing: BillingKind | null;
  /** The price to quote (`priceLabel`); null while unknown. Through the App Store it is the store's own string. */
  price: string | null;
  /** The plans on sale (empty until the store answers, or when it has none). */
  offers: TierOffer[];
  /** How the attempt ended; the plan itself updates by `plan`. `tier`: the plan to buy, the first when omitted. */
  startCloud: (tier?: string) => Promise<StartResult>;
  /** Through the App Store this opens Apple's subscription management. Resolves to whether the service accepted it. */
  cancelCloud: () => Promise<boolean>;
  /** Null where nothing can be restored (only the App Store service can). Resolves to the plan afterwards, or `failed`. */
  restorePurchases: (() => Promise<PlanKind | 'failed' | 'account_conflict'>) | null;
  /** Each of these resolves to whether the service accepted it. */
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
  const service = useMemo<PlanService | null>(() => planServiceFor(SETTINGS_FLAGS, planEnvironmentNow()), []);
  const [plan, setPlan] = useState<PlanState | null>(null);
  const [offer, setOffer] = useState<CloudOffer | null>(null);
  const [offers, setOffers] = useState<TierOffer[]>([]);
  const [paywall, setPaywall] = useState<{ open: boolean; source: PaywallSource }>({ open: false, source: 'plan' });

  const refresh = useCallback(() => {
    if (!service) return;
    service
      .getPlan()
      .then(setPlan)
      .catch((error: unknown) => console.error('[plan] could not read the plan', error));
  }, [service]);

  const loadOffer = useCallback(() => {
    if (!service) return;
    service
      .getOffer()
      .then(setOffer)
      .catch((error: unknown) => console.error('[plan] could not read the offer', error));
    service
      .getOffers()
      .then(setOffers)
      .catch((error: unknown) => console.error('[plan] could not read the plans', error));
  }, [service]);

  useEffect(() => {
    refresh();
    loadOffer();
  }, [refresh, loadOffer]);

  // A purchase finished outside the app, a renewal, a refund: the store says so.
  useEffect(() => {
    if (!service?.onChange) return;
    let unsubscribe: (() => void) | null = null;
    let live = true;
    service
      .onChange(refresh)
      .then((off) => {
        if (live) unsubscribe = off;
        else off();
      })
      .catch((error: unknown) => console.error('[plan] could not listen for plan changes', error));
    return () => {
      live = false;
      unsubscribe?.();
    };
  }, [service, refresh]);

  // Cancelling (or losing) the plan puts "Process on" back to Device: Cloud cannot stay
  // chosen without it. The card itself switches to its active state when the plan turns on.
  useEffect(() => {
    if (!service || plan === null || plan.plan === 'cloud') return;
    // Enterprise is billed outside the store, so a store plan of Free does not mean no plan.
    cloudService
      .status()
      .then((status) => (hasCloudPlan(status) ? null : processOnService.get()))
      .then((setting) => (setting && shouldResetProcessOn(plan, setting.chosen) ? processOnService.set('device') : null))
      .catch((error: unknown) => console.error('[plan] could not reset Process on', error));
  }, [service, plan]);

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

  const startCloud = useCallback(async (tier?: string): Promise<StartResult> => {
    // Only the paywall calls this, and it does not exist with the flag off.
    if (!service) return 'cancelled';
    try {
      const { outcome, plan: next } = await service.startCloud(tier);
      setPlan(next);
      return outcome;
    } catch (error) {
      console.error('[plan] could not start Skjald Cloud', error);
      // The store may have charged before it failed; the plan is whatever it now says.
      refresh();
      return 'failed';
    }
  }, [service, refresh]);

  const restorePurchases = useMemo(() => {
    const restore = service?.restorePurchases?.bind(service);
    if (!restore) return null;
    return async (): Promise<PlanKind | 'failed' | 'account_conflict'> => {
      try {
        const next = await restore();
        setPlan(next);
        return next.plan;
      } catch (error) {
        console.error('[plan] could not restore purchases', error);
        return isEntitlementConflict(error instanceof Error ? error.message : String(error)) ? 'account_conflict' : 'failed';
      }
    };
  }, [service]);

  const controller = useMemo<PlanController>(
    () => ({
      plan,
      billing: service?.billing ?? null,
      price: service ? priceLabel(service.billing, offer) : null,
      offers,
      startCloud,
      cancelCloud: () => run((s) => s.cancelCloud()),
      restorePurchases,
      setFeature: (key, on) => run((s) => s.setFeature(key, on)),
      setCapAtLimit: (on) => run((s) => s.setCapAtLimit(on)),
    }),
    [plan, offer, offers, service, startCloud, restorePurchases, run],
  );

  const paywallController = useMemo<PaywallController>(
    () => ({
      open: (source) => {
        if (!service) return;
        // The price may have failed to load when the page opened; ask again.
        if (!offer) loadOffer();
        setPaywall({ open: true, source });
      },
    }),
    [service, offer, loadOffer],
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
            billing={service.billing}
            price={controller.price}
            plan={plan}
            onStart={startCloud}
            onManage={controller.cancelCloud}
            onRestore={restorePurchases}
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
