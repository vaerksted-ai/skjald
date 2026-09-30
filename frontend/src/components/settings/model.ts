import type { DeviceKind } from '@/hooks/usePlatform';
import type { PlanState } from '@/services/planService';
import { planDescription } from './plan';

/**
 * The Settings model (design handoff v4, "Information architecture > Settings"):
 * six groups and a few sub-pages, identical on iPhone, iPad and Mac. Only the
 * layout differs (components/desk/DeskSettings, components/ios/IosSettingsScreen).
 * Everything here is pure so it can be tested without a DOM.
 */

export type SettingsGroupKey = 'plan' | 'general' | 'recording' | 'transcription' | 'connections' | 'privacy';

/**
 * Sub-pages open from a group's row and show a back link to their parent.
 * `developer` is not in the design's list: it is the pre-v4 raw webhook and
 * local API page, kept reachable only from a link at the foot of `webhooks`.
 */
export type SettingsSubKey = 'vocabulary' | 'models' | 'webhooks' | 'developer' | 'erase' | 'record';

export type SettingsKey = SettingsGroupKey | SettingsSubKey;

/** What Desk opens when nothing was asked for (the prototype's initial `setKey`). */
export const DEFAULT_SETTINGS_KEY: SettingsGroupKey = 'general';

/**
 * Step 8 (erasure request, processing record) flips this. Until then Privacy
 * shows only rows that work, and the two sub-pages do not exist.
 */
export const ENABLE_PRIVACY_TOOLS = false;

/**
 * Step 7 (Skjald Cloud: the paywall, the plan card, the cloud switches). Off by
 * default and inert while off: Plan shows Free only. Skjald Cloud has no backend,
 * so turning it on today shows a preview against a local stand-in (services/planService).
 * Set NEXT_PUBLIC_SKJALD_CLOUD=1 to try it locally.
 */
export const ENABLE_SKJALD_CLOUD = process.env.NEXT_PUBLIC_SKJALD_CLOUD === '1';

export interface SettingsFlags {
  privacyTools: boolean;
  skjaldCloud: boolean;
}

export const SETTINGS_FLAGS: SettingsFlags = { privacyTools: ENABLE_PRIVACY_TOOLS, skjaldCloud: ENABLE_SKJALD_CLOUD };

/** "iPhone", "iPad", "Mac" or "computer", as in "Free · on this iPad". */
export function settingsDeviceName(device: DeviceKind): string {
  switch (device) {
    case 'iphone':
      return 'iPhone';
    case 'ipad':
      return 'iPad';
    case 'mac':
      return 'Mac';
    case 'other':
      return 'computer';
  }
}

interface GroupDef {
  key: SettingsGroupKey;
  label: string;
  description: (device: DeviceKind, plan: PlanState | null) => string;
}

// Labels and descriptions are the prototype's SET_NAV, verbatim. The Plan
// description is live: it is Free's, or "Skjald Cloud · 14k of 100k words" once
// the Cloud flag is on and the plan is Cloud (see `planDescription`).
const GROUPS: readonly GroupDef[] = [
  {
    key: 'plan',
    label: 'Plan',
    description: (device, plan) => planDescription(plan, settingsDeviceName(device)),
  },
  { key: 'general', label: 'General', description: () => 'Notifications, shortcuts' },
  { key: 'recording', label: 'Recording', description: () => 'Microphone, dictation' },
  { key: 'transcription', label: 'Transcription', description: () => 'Language, outcome, words' },
  { key: 'connections', label: 'Connections', description: () => 'Calendar, apps, webhooks' },
  { key: 'privacy', label: 'Privacy & data', description: () => 'Keep & delete, requests' },
];

interface SubPageDef {
  key: SettingsSubKey;
  parent: SettingsGroupKey;
  label: string;
  flag?: keyof SettingsFlags;
}

// SET_SUB in the prototype (vocab, models, advanced, erase, record).
const SUB_PAGES: readonly SubPageDef[] = [
  { key: 'vocabulary', parent: 'transcription', label: 'Vocabulary' },
  { key: 'models', parent: 'transcription', label: 'Models' },
  { key: 'webhooks', parent: 'connections', label: 'Webhooks and local API' },
  { key: 'developer', parent: 'connections', label: 'Developer' },
  { key: 'erase', parent: 'privacy', label: 'Someone asked to be removed', flag: 'privacyTools' },
  { key: 'record', parent: 'privacy', label: 'Processing record', flag: 'privacyTools' },
];

export interface SettingsGroupItem {
  key: SettingsGroupKey;
  label: string;
  description: string;
}

/**
 * The six groups in order, with the descriptions live for this device and
 * plan. `plan` is null while Skjald Cloud is off, or before the service answers.
 */
export function settingsGroups(device: DeviceKind, plan: PlanState | null = null): SettingsGroupItem[] {
  return GROUPS.map((g) => ({ key: g.key, label: g.label, description: g.description(device, plan) }));
}

const SUB_BY_KEY = new Map<SettingsKey, SubPageDef>(SUB_PAGES.map((s) => [s.key, s]));
const GROUP_BY_KEY = new Map<SettingsKey, GroupDef>(GROUPS.map((g) => [g.key, g]));

export function isSettingsKey(value: string): value is SettingsKey {
  return GROUP_BY_KEY.has(value as SettingsKey) || SUB_BY_KEY.has(value as SettingsKey);
}

/** False for the two Privacy tools while `flags.privacyTools` is off. */
export function isSettingsPageAvailable(key: SettingsKey, flags: SettingsFlags = SETTINGS_FLAGS): boolean {
  const sub = SUB_BY_KEY.get(key);
  return !sub?.flag || flags[sub.flag];
}

/** The group a page belongs to: itself for a group, its parent for a sub-page. */
export function settingsGroupOf(key: SettingsKey): SettingsGroupKey {
  return SUB_BY_KEY.get(key)?.parent ?? (key as SettingsGroupKey);
}

/** The group a sub-page returns to; null for a group. */
export function settingsParentOf(key: SettingsKey): SettingsGroupKey | null {
  return SUB_BY_KEY.get(key)?.parent ?? null;
}

/** "Privacy & data", "Vocabulary". */
export function settingsLabel(key: SettingsKey): string {
  return (GROUP_BY_KEY.get(key) ?? SUB_BY_KEY.get(key))?.label ?? '';
}

/** The header's crumb: "Transcription › Vocabulary" for a sub-page, the group's label otherwise. */
export function settingsCrumb(key: SettingsKey): string {
  const parent = settingsParentOf(key);
  return parent ? `${settingsLabel(parent)} › ${settingsLabel(key)}` : settingsLabel(key);
}

/**
 * A page to show for an asked-for key: the key itself when it exists and is
 * available, otherwise the default.
 */
export function resolveSettingsKey(
  requested: string | null | undefined,
  flags: SettingsFlags = SETTINGS_FLAGS,
): SettingsKey {
  return requested && isSettingsKey(requested) && isSettingsPageAvailable(requested, flags)
    ? requested
    : DEFAULT_SETTINGS_KEY;
}

/**
 * Things a device may not offer. Data, so pages ask `settingsFeature` rather
 * than testing the platform themselves (README constraint 3: dictation, global
 * hotkeys, the menu bar and autostart are desktop-only; iPhone and iPad hear
 * the room only).
 */
export type SettingsFeature =
  | 'dictation'
  | 'globalHotkey'
  | 'menuBar'
  | 'autostart'
  /** The Call audio row that records the other side of a call. */
  | 'callAudio'
  /** The Call audio row that explains why the other side cannot be recorded. */
  | 'callAudioUnavailable';

const DESKTOP: readonly DeviceKind[] = ['mac', 'other'];
const TOUCH: readonly DeviceKind[] = ['iphone', 'ipad'];

const FEATURE_DEVICES: Record<SettingsFeature, readonly DeviceKind[]> = {
  dictation: DESKTOP,
  globalHotkey: DESKTOP,
  menuBar: DESKTOP,
  autostart: DESKTOP,
  callAudio: DESKTOP,
  callAudioUnavailable: TOUCH,
};

export function settingsFeature(feature: SettingsFeature, device: DeviceKind): boolean {
  return FEATURE_DEVICES[feature].includes(device);
}

/** "Words used" turns its note to a warning from here (README, Plan: "the note changes at 80%"). */
export const METER_NEAR_LIMIT = 0.8;

export function meterIsNearLimit(fraction: number): boolean {
  return fraction >= METER_NEAR_LIMIT;
}

/**
 * The pre-v4 routes under /settings, each now rendering the shell on the page
 * that owns its content, so deep links (toasts, other screens) keep working.
 * `/settings` itself is not listed: it shows the phone's list, and the desk's
 * default page.
 */
export const SETTINGS_ROUTE_PAGES: Readonly<Record<string, SettingsKey>> = {
  '/settings/general': 'general',
  '/settings/recording': 'recording',
  '/settings/dictation': 'recording',
  '/settings/language': 'transcription',
  '/settings/vocabulary': 'vocabulary',
  '/settings/models': 'models',
  '/settings/calendar': 'connections',
  '/settings/destinations': 'webhooks',
  '/settings/developer': 'developer',
  '/settings/retention': 'privacy',
};

function withoutTrailingSlash(pathname: string): string {
  return pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
}

/** True when the settings shell draws this route itself (the iPhone's top bar steps aside). */
export function isSettingsShellPath(pathname: string): boolean {
  const path = withoutTrailingSlash(pathname);
  return path === '/settings' || path in SETTINGS_ROUTE_PAGES;
}
