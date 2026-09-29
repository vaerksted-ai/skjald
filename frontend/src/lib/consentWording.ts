/**
 * The recording announcement shown on the consent card. LEGAL COPY: these
 * strings are reviewed, not translated - never edit or machine-translate them
 * in code (design handoff Open decision 3: sign-off owner still to be named).
 *
 * Release 1 ships one wording per device region, with no jurisdiction tabs
 * and no blocking behaviour: the card never holds recording back.
 */

export interface ConsentWording {
  region: string;
  /** Shown at the right of the card's eyebrow. */
  label: string;
  language: string;
  text: string;
}

/** iPhone wordings (Skjald iOS v2 prototype). */
const PHONE_WORDINGS: Record<string, Omit<ConsentWording, 'region'>> = {
  DK: {
    label: 'Danmark',
    language: 'da',
    text: 'Jeg optager det her møde. Optagelsen og referatet bliver på min telefon.',
  },
  DE: {
    label: 'Deutschland',
    language: 'de',
    text: 'Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Telefon. Ist das für alle in Ordnung?',
  },
  FR: {
    label: 'France',
    language: 'fr',
    text: 'J’enregistre cette réunion. L’enregistrement et le compte rendu restent sur mon téléphone.',
  },
};

/** iPad and Mac wordings (Skjald iPad and Mac v2 prototype). */
const MACHINE_WORDINGS: Record<string, Omit<ConsentWording, 'region'>> = {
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

// PENDING LEGAL SIGN-OFF: not in the design prototypes; drafted to match the
// reviewed wordings above.
const PHONE_FALLBACK: Omit<ConsentWording, 'region' | 'label'> = {
  language: 'en',
  text: 'I’m recording this meeting. The recording and the notes stay on my phone.',
};
const MACHINE_FALLBACK: Omit<ConsentWording, 'region' | 'label'> = {
  language: 'en',
  text: 'I’m recording this meeting. The recording and the notes stay on my computer.',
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

/** `onPhone` picks the iPhone wording ("on my phone") over the iPad/Mac one ("on my machine"). */
export function consentWordingFor(region: string, onPhone = true): ConsentWording {
  const known = (onPhone ? PHONE_WORDINGS : MACHINE_WORDINGS)[region];
  if (known) return { region, ...known };
  let label = region;
  try {
    label = region ? (new Intl.DisplayNames(['en'], { type: 'region' }).of(region) ?? region) : '';
  } catch {
    // Keep the bare code.
  }
  return { region, label, ...(onPhone ? PHONE_FALLBACK : MACHINE_FALLBACK) };
}
