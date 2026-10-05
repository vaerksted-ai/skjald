import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/**
 * In-App Purchase through StoreKit 2 (frontend/src-tauri/src/storekit.rs,
 * tauri-plugin-storekit). Every call resolves to null off iOS, where the Rust
 * commands answer `{ supported: false }`, so these can be called anywhere; the
 * plan service only calls them on iOS, and only while Skjald Cloud is on.
 *
 * StoreKit's JWS check runs on the device and only verified transactions count.
 * There is no server that also checks them.
 */

export interface StoreProduct {
  id: string;
  displayName: string;
  /** The store's localized price ("49,00 kr."): the only price that may be shown. */
  displayPrice: string;
  /** The decimal amount ("39"), for logic only. */
  price: string;
  currencyCode: string;
  periodUnit?: 'day' | 'week' | 'month' | 'year';
  periodValue?: number;
}

/**
 * `success`: a verified, finished transaction. `pending`: Ask to Buy or similar,
 * the outcome arrives later as an `entitlement_changed` event. `cancelled`: the
 * person backed out. `unverified`: StoreKit could not verify it, so not entitled.
 */
export type PurchaseState = 'success' | 'pending' | 'cancelled' | 'unverified';

export interface PurchaseOutcome {
  state: PurchaseState;
  productId: string;
  transactionId?: string;
  /** ISO 8601, UTC. */
  expiresAt?: string;
  /**
   * The transaction's JWS (`VerificationResult.jwsRepresentation`), for the cloud service to
   * verify. Absent until the Swift plugin returns it; see `registerCloudEntitlement`.
   */
  signedTransaction?: string;
}

export interface StoreEntitlement {
  productId: string;
  /** ISO 8601, UTC. */
  expiresAt?: string;
  willRenew: boolean;
  isInTrial: boolean;
  /** The JWS of the current transaction; absent until the Swift plugin returns it. */
  signedTransaction?: string;
}

export interface StoreEntitlements {
  active: StoreEntitlement[];
}

/** `entitlement_changed`: a purchase finished outside the app, a renewal, a refund or a family-sharing change. */
export interface StoreKitEvent {
  kind: 'entitlement_changed';
}

type Answer<T> = { supported: false } | ({ supported: true } & T);

/** The payload of a supported answer, or null off iOS. */
export function payloadOf<T>(answer: Answer<T>): T | null {
  return answer.supported ? answer : null;
}

export const storeKitService = {
  products: async (ids: string[]): Promise<StoreProduct[] | null> => {
    const answer = payloadOf(await invoke<Answer<{ products: StoreProduct[] }>>('storekit_products', { ids }));
    return answer?.products ?? null;
  },

  /** `appAccountToken` ties Apple's transaction to the signed-in Skjald account (contract-v3). */
  purchase: async (id: string, appAccountToken?: string | null): Promise<PurchaseOutcome | null> =>
    payloadOf(await invoke<Answer<PurchaseOutcome>>('storekit_purchase', { id, appAccountToken: appAccountToken ?? null })),

  /** `AppStore.sync()`, then the entitlements. */
  restore: async (): Promise<StoreEntitlements | null> =>
    payloadOf(await invoke<Answer<StoreEntitlements>>('storekit_restore')),

  entitlements: async (): Promise<StoreEntitlements | null> =>
    payloadOf(await invoke<Answer<StoreEntitlements>>('storekit_entitlements')),

  /** Resolves when the system's subscription sheet is dismissed. False off iOS. */
  manageSubscriptions: async (): Promise<boolean> =>
    payloadOf(await invoke<Answer<Record<never, never>>>('storekit_manage_subscriptions')) !== null,

  onEvent: (handler: (event: StoreKitEvent) => void): Promise<UnlistenFn> =>
    listen<StoreKitEvent>('storekit-event', (e) => handler(e.payload)),
};
