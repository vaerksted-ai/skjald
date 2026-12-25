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
  // The ladder in the Price map (CCO, 15 Dec 2026): Cloud 29 is 4 h and Cloud 59 is 9 h at 150 words a minute. The ranks are
  // the service's (`tiers.rank`). Cloud Unlimited joins when it can be bought. The retired Personal Cloud (3002) and Business
  // (3003) are not sold; an account that still holds one is shown by the service's own tier name.
  { tier: 'cloud29', productId: '3005', name: 'Cloud 29', words: 36_000, rank: 2 },
  { tier: 'cloud59', productId: '3006', name: 'Cloud 59', words: 81_000, rank: 4 },
];

/** The plan bought when none is named. */
export const DEFAULT_CLOUD_TIER = 'cloud29';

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

/** A card price as the service reports it: `amount` in the currency's smallest unit (øre, cents), VAT included. */
export interface CardPrice {
  tier: string;
  amount: number;
  currency: string;
  interval: string;
}

/** "49,00 kr." / "$9.00": the amount in the currency's own style. Stripe amounts are in minor units, so 2 decimals except zero-decimal currencies. */
export function formatCardPrice(price: CardPrice, locale?: string): string {
  const currency = price.currency.toUpperCase();
  const digits = new Intl.NumberFormat(locale, { style: 'currency', currency }).resolvedOptions().maximumFractionDigits ?? 2;
  const major = price.amount / 10 ** digits;
  return new Intl.NumberFormat(locale, { style: 'currency', currency, minimumFractionDigits: major % 1 === 0 ? 0 : digits }).format(major);
}

/** Every plan, priced from the service's card prices; a plan the service did not price is listed without one. */
export function offersWithCardPrices(prices: readonly CardPrice[], locale?: string): TierOffer[] {
  return CLOUD_PRODUCTS.map((p) => {
    const found = prices.find((c) => c.tier === p.tier && c.interval === 'month');
    return { ...p, displayPrice: found ? formatCardPrice(found, locale) : null };
  });
}
