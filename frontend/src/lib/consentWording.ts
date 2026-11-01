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
  /** English line added under `text` when the meeting goes to Skjald Cloud; absent for a device meeting. */
  cloudLine?: string;
}

/** What leaves the device when a meeting goes to Skjald Cloud: the audio, or (a transcript exists) only its text. */
export type CloudSend = 'audio' | 'text';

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

// PENDING LEGAL SIGN-OFF: the `audio` line is the draft in docs/COUNSEL_BRIEF_APP_STORE.md section 3, quoted
// exactly. The `text` line is that draft with "the audio is uploaded" changed to say only the transcript text
// goes (the transcript-only path, same section); counsel has not read it. English only until counsel and a
// native speaker have read Danish, German and French.
const CLOUD_LINES: Record<CloudSend, string> = {
  audio:
    'I’m recording this meeting. If I send it to Skjald Cloud, the audio is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.',
  text: 'I’m recording this meeting. If I send it to Skjald Cloud, the transcript text (not the audio) is uploaded to Skjald’s service and its AI providers, which may be outside the EU, and deleted after it is written up.',
};

/**
 * Whether the region's own sentence is dropped from the card for a Cloud meeting. It says the recording
 * "stays on my machine" in every region (Danish, German and French, and the English fallback), which is false
 * for Cloud, and those texts cannot be rewritten until counsel and a native speaker have read new ones. The
 * CPO ruled on 2026-11-01: hide it, so the English Cloud line stands alone. Set to false to show both again.
 * (Hiding it in Germany also drops "Ist das für alle in Ordnung?"; the agree-first gate itself is separate
 * and untouched.) The card's language becomes English with it, so the consent record matches what was shown.
 */
export const HIDE_REGION_TEXT_FOR_CLOUD = true;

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

/**
 * Where this meeting's write-up goes, from Settings > Write-ups (`api_get_process_on`), as what leaves
 * the device; null when nothing does. Cloud, and Cloud only, record only and upload the audio. Ask each
 * time transcribes here first, so a Cloud answer sends the text. A Cloud that is not connected is the
 * device, as in the core, except Cloud only, which waits for Cloud and keeps the audio until it can go.
 */
export function cloudSendFor(setting: { chosen: string; available: boolean }): CloudSend | null {
  if (setting.chosen === 'cloud_only') return 'audio';
  if (!setting.available) return null;
  if (setting.chosen === 'cloud') return 'audio';
  return setting.chosen === 'ask' ? 'text' : null;
}

/** Everything the card says, as one string: what the consent record keeps. */
export function announcedText(wording: ConsentWording): string {
  return [wording.text, wording.cloudLine].filter(Boolean).join('\n\n');
}

export function consentWordingFor(region: string, cloud: CloudSend | null = null): ConsentWording {
  const base = regionWording(region);
  if (!cloud) return base;
  const cloudLine = CLOUD_LINES[cloud];
  if (HIDE_REGION_TEXT_FOR_CLOUD) return { ...base, text: '', language: 'en', cloudLine };
  return { ...base, cloudLine };
}

function regionWording(region: string): ConsentWording {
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
