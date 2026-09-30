import type { DeviceKind } from '@/hooks/usePlatform';
import type { RetentionPeriod } from '@/services/sessionService';
import type { PlanState } from '@/services/planState';

/**
 * The Settings model (design handoff v5, "More screens" and section 4 "Fold"): ONE level,
 * six rows, identical on iPhone, iPad and Mac. Language, Where outcomes go, Calendar,
 * Announce before recording (a switch), Privacy and Skjald Cloud (behind a flag). Desktop adds
 * a seventh, "Developer", for what v5 hides: model choice, dictation, the local API, raw
 * webhooks and the recording devices. Only the layout differs (components/desk/DeskSettings,
 * components/ios/IosSettingsScreen). Everything here is pure so it can be tested without a DOM.
 */

export type SettingsGroupKey =
  | 'language'
  | 'destinations'
  | 'calendar'
  | 'general'
  | 'privacy'
  | 'cloud'
  | 'processOn'
  | 'developer';

/**
 * Sub-pages open from Privacy's rows and show a back link to it. They are the two pages that
 * are long enough to be their own screens in the prototype ("Remove a person" and the record).
 */
export type SettingsSubKey = 'erase' | 'record';

export type SettingsKey = SettingsGroupKey | SettingsSubKey;

/** What Desk opens when nothing was asked for: the first row. */
export const DEFAULT_SETTINGS_KEY: SettingsGroupKey = 'language';

/**
 * The erasure request and the processing record. When off, Privacy shows only its other
 * rows and the two sub-pages do not exist.
 */
export const ENABLE_PRIVACY_TOOLS = true;

/**
 * Skjald Cloud (the offer, the paywall, the plan card, the cloud switches). Off by default and
 * inert while off: the row is not in the list. Skjald Cloud has no backend, so turning it on
 * today shows the offer against a local stand-in or the App Store plumbing (services/planService).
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
  /** The Developer row: model choice, dictation, local API, raw webhooks, devices. Not on iOS. */
  | 'developer'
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
  developer: DESKTOP,
  callAudio: DESKTOP,
  callAudioUnavailable: TOUCH,
};

export function settingsFeature(feature: SettingsFeature, device: DeviceKind): boolean {
  return FEATURE_DEVICES[feature].includes(device);
}

interface GroupDef {
  key: SettingsGroupKey;
  /** The row's label in the list (the prototype's `settingsRows`). */
  label: string;
  /** The page's heading, when it differs from the row (Announce opens "General"). */
  title?: string;
  flag?: keyof SettingsFlags;
  feature?: SettingsFeature;
}

// Labels are the prototype's, verbatim.
const GROUPS: readonly GroupDef[] = [
  { key: 'language', label: 'Language' },
  { key: 'destinations', label: 'Where outcomes go' },
  { key: 'calendar', label: 'Calendar' },
  { key: 'general', label: 'Announce before recording', title: 'General' },
  { key: 'privacy', label: 'Privacy' },
  { key: 'cloud', label: 'Skjald Cloud', flag: 'skjaldCloud' },
  { key: 'processOn', label: 'Process on', flag: 'skjaldCloud' },
  { key: 'developer', label: 'Developer', feature: 'developer' },
];

interface SubPageDef {
  key: SettingsSubKey;
  parent: SettingsGroupKey;
  label: string;
  flag?: keyof SettingsFlags;
}

const SUB_PAGES: readonly SubPageDef[] = [
  { key: 'erase', parent: 'privacy', label: 'Remove a person', flag: 'privacyTools' },
  { key: 'record', parent: 'privacy', label: 'Processing record', flag: 'privacyTools' },
];

/** The row kinds: a link opens its page; the toggle is a switch in the list itself. */
export interface SettingsRowItem {
  key: SettingsGroupKey;
  label: string;
  kind: 'link' | 'toggle';
}

/**
 * The rows of the list in order, for this device and these flags: the six of the prototype
 * (Skjald Cloud only while its flag is on) plus Developer on desktop.
 */
export function settingsRows(device: DeviceKind, flags: SettingsFlags = SETTINGS_FLAGS): SettingsRowItem[] {
  return GROUPS.filter((g) => groupAvailable(g, flags, device)).map((g) => ({
    key: g.key,
    label: g.label,
    kind: g.key === 'general' ? 'toggle' : 'link',
  }));
}

function groupAvailable(g: GroupDef, flags: SettingsFlags, device: DeviceKind | null): boolean {
  if (g.flag && !flags[g.flag]) return false;
  if (g.feature && device !== null && !settingsFeature(g.feature, device)) return false;
  return true;
}

const SUB_BY_KEY = new Map<SettingsKey, SubPageDef>(SUB_PAGES.map((s) => [s.key, s]));
const GROUP_BY_KEY = new Map<SettingsKey, GroupDef>(GROUPS.map((g) => [g.key, g]));

export function isSettingsKey(value: string): value is SettingsKey {
  return GROUP_BY_KEY.has(value as SettingsKey) || SUB_BY_KEY.has(value as SettingsKey);
}

/**
 * False for a page its flag or device rules out: Privacy's two tools while `privacyTools` is
 * off, Skjald Cloud while its flag is off, Developer where `device` is not desktop. A page is
 * judged by the device only when one is given.
 */
export function isSettingsPageAvailable(
  key: SettingsKey,
  flags: SettingsFlags = SETTINGS_FLAGS,
  device: DeviceKind | null = null,
): boolean {
  const sub = SUB_BY_KEY.get(key);
  if (sub) return !sub.flag || flags[sub.flag];
  const group = GROUP_BY_KEY.get(key);
  return !group || groupAvailable(group, flags, device);
}

/** The group a page belongs to: itself for a group, its parent for a sub-page. */
export function settingsGroupOf(key: SettingsKey): SettingsGroupKey {
  return SUB_BY_KEY.get(key)?.parent ?? (key as SettingsGroupKey);
}

/** The group a sub-page returns to; null for a group. */
export function settingsParentOf(key: SettingsKey): SettingsGroupKey | null {
  return SUB_BY_KEY.get(key)?.parent ?? null;
}

/** The row's label: "Announce before recording", "Privacy". */
export function settingsLabel(key: SettingsKey): string {
  return (GROUP_BY_KEY.get(key) ?? SUB_BY_KEY.get(key))?.label ?? '';
}

/** The page's heading: what the header shows ("General" for the Announce row's page). */
export function settingsTitle(key: SettingsKey): string {
  return GROUP_BY_KEY.get(key)?.title ?? settingsLabel(key);
}

/** The header's crumb: "Privacy › Remove a person" for a sub-page, the group's title otherwise. */
export function settingsCrumb(key: SettingsKey): string {
  const parent = settingsParentOf(key);
  return parent ? `${settingsTitle(parent)} › ${settingsLabel(key)}` : settingsTitle(key);
}

/**
 * A page to show for an asked-for key: the key itself when it exists and is available on this
 * device, otherwise the default.
 */
export function resolveSettingsKey(
  requested: string | null | undefined,
  flags: SettingsFlags = SETTINGS_FLAGS,
  device: DeviceKind | null = null,
): SettingsKey {
  return requested && isSettingsKey(requested) && isSettingsPageAvailable(requested, flags, device)
    ? requested
    : DEFAULT_SETTINGS_KEY;
}

// --- Row values (the grey text at the right of a row) ----------------------------------

/** "Auto" while the outcome follows the meeting's language, else the language's name. */
export function languageValue(pinned: string | null, labelFor: (code: string) => string): string {
  return pinned ? labelFor(pinned) : 'Auto';
}

/** "Notion, Mail", "Notion, Mail +1", or "None": the destinations that are switched on. */
export function destinationsValue(destinations: readonly { name: string; enabled: boolean }[]): string {
  const on = destinations.filter((d) => d.enabled).map((d) => d.name);
  if (on.length === 0) return 'None';
  return on.length <= 2 ? on.join(', ') : `${on.slice(0, 2).join(', ')} +${on.length - 2}`;
}

/** "Google", "Google, Outlook", or "Off": the calendars that are connected. */
export function calendarValue(connected: readonly string[]): string {
  return connected.length === 0 ? 'Off' : connected.join(', ');
}

/** "Keep 90 days", or "Keep all": how long the recordings stay. */
export function privacyValue(audio: RetentionPeriod): string {
  switch (audio) {
    case '7d':
      return 'Keep 7 days';
    case '30d':
      return 'Keep 30 days';
    case '90d':
      return 'Keep 90 days';
    case 'keep':
      return 'Keep all';
  }
}

/** "Device" or "Cloud": where the audio is processed (the choice, as the row shows it). */
export function processOnValue(chosen: 'device' | 'cloud' | null): string {
  return chosen === 'cloud' ? 'Cloud' : 'Device';
}

/** "Off" until a plan is bought; "On" on Skjald Cloud. */
export function cloudValue(plan: Pick<PlanState, 'plan'> | null): string {
  return plan?.plan === 'cloud' ? 'On' : 'Off';
}

/** "Words used" turns its note to a warning from here (README, Plan: "the note changes at 80%"). */
export const METER_NEAR_LIMIT = 0.8;

export function meterIsNearLimit(fraction: number): boolean {
  return fraction >= METER_NEAR_LIMIT;
}

/**
 * The pre-v5 routes under /settings, each now rendering the shell on the page that owns its
 * content, so deep links (toasts, other screens) keep working. `/settings` itself is not
 * listed: it shows the phone's list, and the desk's default page.
 */
export const SETTINGS_ROUTE_PAGES: Readonly<Record<string, SettingsKey>> = {
  '/settings/general': 'general',
  '/settings/recording': 'developer',
  '/settings/dictation': 'developer',
  '/settings/language': 'language',
  '/settings/vocabulary': 'language',
  '/settings/models': 'developer',
  '/settings/calendar': 'calendar',
  '/settings/destinations': 'destinations',
  '/settings/developer': 'developer',
  '/settings/retention': 'privacy',
  '/settings/privacy': 'privacy',
  '/settings/cloud': 'cloud',
};

function withoutTrailingSlash(pathname: string): string {
  return pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
}

/** True when the settings shell draws this route itself (the iPhone's top bar steps aside). */
export function isSettingsShellPath(pathname: string): boolean {
  const path = withoutTrailingSlash(pathname);
  return path === '/settings' || path in SETTINGS_ROUTE_PAGES;
}
