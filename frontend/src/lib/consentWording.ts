/**
 * The recording announcement shown on the announcement card (design handoff v4,
 * "Announce the recording"). LEGAL COPY: these strings are reviewed, not
 * translated - never edit or machine-translate them in code.
 *
 * PENDING LEGAL SIGN-OFF: the v4 prototype's strings for Danmark, Deutschland
 * and France are quoted exactly, but who signs them off is still an open
 * decision (handoff "Open decisions": "Who signs off the announcement
 * strings? They are legal copy."). Until a name is on it, treat every string
 * in this file as a draft.
 *
 * The prototype has one wording per country and no phone / iPad / Mac
 * variants: all three say "min maskine", "meinem Rechner", "ma machine".
 */

export interface ConsentWording {
  region: string;
  /** Shown at the right of the card's eyebrow. */
  label: string;
  language: string;
  text: string;
}

// PENDING LEGAL SIGN-OFF (see the header): quoted from the v4 prototype's `JUR` table.
const WORDINGS: Record<string, Omit<ConsentWording, 'region'>> = {
  DK: {
    label: 'Danmark',
    language: 'da',
    text: 'Jeg optager det her møde. Optagelsen og referatet bliver på min maskine.',
  },
  DE: {
    label: 'Deutschland',
    language: 'de',
    text: 'Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Rechner. Ist das für alle in Ordnung?',
  },
  FR: {
    label: 'France',
    language: 'fr',
    text: 'J’enregistre cette réunion. L’enregistrement et le compte rendu restent sur ma machine.',
  },
};

// PENDING LEGAL SIGN-OFF: not in the design prototype; drafted to match the
// prototype's wording for the countries it does cover.
const FALLBACK: Omit<ConsentWording, 'region' | 'label'> = {
  language: 'en',
  text: 'I’m recording this meeting. The recording and the notes stay on my machine.',
};

/** The device region ("DK"), from the webview locale (which follows the OS). */
export function deviceRegion(): string {
  const locales = [
    ...(typeof navigator !== 'undefined' ? (navigator.languages ?? [navigator.language]) : []),
    Intl.DateTimeFormat().resolvedOptions().locale,
  ];
  for (const tag of locales) {
    try {
      const region = new Intl.Locale(tag).maximize().region;
      if (region) return region.toUpperCase();
    } catch {
      // Malformed tag - try the next one.
    }
  }
  return '';
}

export function consentWordingFor(region: string): ConsentWording {
  const known = WORDINGS[region];
  if (known) return { region, ...known };
  let label = region;
  try {
    label = region ? (new Intl.DisplayNames(['en'], { type: 'region' }).of(region) ?? region) : '';
  } catch {
    // Keep the bare code.
  }
  return { region, label, ...FALLBACK };
}
