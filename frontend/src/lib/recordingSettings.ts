import type { DeviceKind, Platform } from '@/hooks/usePlatform';
import { consentWordingFor } from '@/lib/consentWording';
import type { CallAudioPermission } from '@/services/permissionService';

/**
 * The pure rules behind Settings > Recording and the file location row: copy that follows a
 * choice, and how a permission or a platform decides what a row says. No React, no Tauri.
 */

/** The file manager's name on this desktop ("Show in Finder"); null where nothing can be opened. */
export function openFolderLabel(device: DeviceKind, platform: Platform): string | null {
  if (device === 'iphone' || device === 'ipad') return null;
  if (device === 'mac') return 'Show in Finder';
  return platform === 'windows' ? 'Show in Explorer' : 'Open folder';
}

/** The countries "Where you record" offers, in the design's order, labelled as the announcement is. */
export const WHERE_YOU_RECORD_OPTIONS: readonly { value: string; label: string }[] = ['DK', 'DE', 'FR'].map(
  (region) => ({ value: region, label: consentWordingFor(region).label }),
);

/** "Danish" for "da". */
export function languageName(code: string): string {
  try {
    return new Intl.DisplayNames(['en'], { type: 'language' }).of(code) ?? code;
  } catch {
    return code;
  }
}

/**
 * What the choice means, under "Where you record". `strict` and `language` come from the core
 * (consent.rs), so a country it treats differently changes this line without a frontend edit.
 */
export function whereYouRecordDescription(rule: { strict: boolean; language: string }): string {
  const lead = rule.strict ? 'Everyone must agree before anything is kept.' : 'Telling people is enough.';
  return `${lead} The announcement is in ${languageName(rule.language)}.`;
}

/** What the Call audio row shows on a Mac or another desktop. */
export type CallAudioRowState =
  /** The permission has not been read yet. */
  | 'loading'
  /** The platform records call audio without a permission Skjald can ask for. */
  | 'hidden'
  | 'recorded'
  /** Never asked: the button asks. */
  | 'allow'
  /** Refused: only System Settings can change it. */
  | 'open-settings';

/** Only `granted` reads "Recorded"; the row is hidden when the platform has no such permission. */
export function callAudioRowState(permission: CallAudioPermission | null): CallAudioRowState {
  if (!permission) return 'loading';
  if (!permission.supported || permission.status === 'unsupported') return 'hidden';
  switch (permission.status) {
    case 'granted':
      return 'recorded';
    case 'denied':
      return 'open-settings';
    case 'notRequested':
      return 'allow';
  }
}
