/**
 * The Skjald Cloud plans that can be bought, as the app knows them. The service owns the real limits
 * (`tiers` table, `APPLE_PRODUCT_TIERS`, `STRIPE_PRICE_TIERS`); `words` here is only what the page says
 * before an account has a tier, so keep it in step with the service. The App Store product ids are the
 * ones created in App Store Connect and must match `Skjald.storekit` for local testing.
 *
 * A plan is offered only when the store returns its product, so a plan that has not been created in
 * App Store Connect yet simply does not appear on iPhone and iPad.
 */
export interface CloudProduct {
  /** The service's tier id (`tiers.id`), also the Stripe checkout's `tier`. */
  tier: string;
  /** The App Store product id. A string, not a number. */
  productId: string;
  name: string;
  /** Words a month. */
  words: number;
  /** Higher is bigger (`tiers.rank`). */
  rank: number;
}

export const CLOUD_PRODUCTS: readonly CloudProduct[] = [
  { tier: 'personal', productId: '3002', name: 'Personal Cloud', words: 100_000, rank: 1 },
  { tier: 'business', productId: '3003', name: 'Business', words: 300_000, rank: 2 },
];

/** The plan bought when none is named. */
export const DEFAULT_CLOUD_TIER = 'personal';

export const CLOUD_PRODUCT_IDS: readonly string[] = CLOUD_PRODUCTS.map((p) => p.productId);

export interface TierOffer extends CloudProduct {
  /** The store's own price string; null where the app does not know it (card, stand-in). */
  displayPrice: string | null;
}

export function productForTier(tier: string | undefined): CloudProduct | undefined {
  return CLOUD_PRODUCTS.find((p) => p.tier === (tier ?? DEFAULT_CLOUD_TIER));
}

/** The offers the store actually has, in rank order. Products the store did not return are left out. */
export function offersFromStore(products: readonly { id: string; displayPrice: string }[]): TierOffer[] {
  return CLOUD_PRODUCTS.flatMap((p) => {
    const found = products.find((s) => s.id === p.productId);
    return found ? [{ ...p, displayPrice: found.displayPrice }] : [];
  });
}

/** Every plan, with no price: where the store does not say (card, stand-in). */
export function offersWithoutPrices(): TierOffer[] {
  return CLOUD_PRODUCTS.map((p) => ({ ...p, displayPrice: null }));
}

/** The plans above `currentTier` (all of them when there is none), for an upgrade. */
export function upgradeOffers(offers: readonly TierOffer[], currentTier: string | null | undefined): TierOffer[] {
  const current = CLOUD_PRODUCTS.find((p) => p.tier === currentTier)?.rank ?? 0;
  return offers.filter((o) => o.rank > current);
}
