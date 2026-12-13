import type { DeviceKind } from '@/hooks/usePlatform';
import type { RetentionPeriod } from '@/services/sessionService';
import type { PlanState } from '@/services/planState';

/**
 * The Settings model (design handoff v5.1): grouped rows, identical on iPhone, iPad and Mac.
 * Account, Processing (Process meetings, Models on a touch device), Meetings (Recording, Calendar & reminders,
 * Permissions, Send to), Privacy & data, App (Appearance, About), and on desktop Devices (Developer: model choice, dictation, the
 * local API, raw webhooks and the recording devices). Only the layout differs
 * (components/desk/DeskSettings, components/ios/IosSettingsScreen). Everything here is pure
 * so it can be tested without a DOM.
 */

export type SettingsGroupKey =
  | 'general'
  | 'calendar'
  | 'appearance'
  | 'about'
  | 'permissions'
  | 'destinations'
  | 'account'
  | 'cloud'
  | 'privacy'
  | 'watch'
  | 'models'
  | 'developer';

/**
 * Sub-pages open from Privacy's rows and show a back link to it. They are the two pages that
 * are long enough to be their own screens in the prototype ("Remove a person" and the record).
 */
export type SettingsSubKey = 'language' | 'erase' | 'record' | 'notifications';

export type SettingsKey = SettingsGroupKey | SettingsSubKey;

/** What Desk opens when nothing was asked for: the first row. */
export const DEFAULT_SETTINGS_KEY: SettingsGroupKey = 'general';

/**
 * The erasure request and the processing record. When off, Privacy shows only its other
 * rows and the two sub-pages do not exist.
 */
export const ENABLE_PRIVACY_TOOLS = true;

/**
 * Skjald Cloud (the offer, the paywall, the plan card, the cloud switches). Always on: the
 * row is in the list in every build. Cloud still takes effect only when chosen and connected
 * (see `cloud_processing.rs`), so Device stays the default for processing.
 */
export const ENABLE_SKJALD_CLOUD = true;

/**
 * "Your own server" on the Skjald Cloud page: a service address and an app key, so a customer's IT can run the
 * Cloud service (`cloud/`) on its own infrastructure. **Off**: nothing of it shows while off, and the app keeps
 * talking to the address it was built with (Værksted Cloud). Developer mode (`cloudDevEnabled`) shows the same
 * rows regardless. Turn on for the build that ships it, after the deploy guide exists.
 */
export const ENABLE_OWN_SERVER = false;

export interface SettingsFlags {
  privacyTools: boolean;
  skjaldCloud: boolean;
  /** True while a watch is paired (known only at runtime, so not part of `SETTINGS_FLAGS`). */
  appleWatch?: boolean;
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
 * the room only, unless the build carries the call-audio extension).
 */
export type SettingsFeature =
  | 'dictation'
  | 'globalHotkey'
  | 'menuBar'
  | 'autostart'
  /** The Developer row: model choice, dictation, local API, raw webhooks, devices. Not on iOS. */
  | 'developer'
  /** The Models row: the speech and outcome model, where there is no Developer row. */
  | 'models'
  /** The Call audio row that records the other side of a call. */
  | 'callAudio'
  /** The Call audio row that explains why the other side cannot be recorded. */
  | 'callAudioUnavailable'
  /** The Permissions row: the microphone and call audio. Windows and Linux have no such gate. */
  | 'permissions'
  /** The Apple Watch row: a watch pairs with an iPhone only (and only shows once `watch_status` says paired). */
  | 'appleWatch'
  /**
   * The Account page and the plan: plans, the words meter, the paywall and any trial or price line. Hidden on Mac
   * (10 Dec pricing change), so no plan number can be wrong there. Device processing does not need any of it.
   */
  | 'plans';

const DESKTOP: readonly DeviceKind[] = ['mac', 'other'];
const TOUCH: readonly DeviceKind[] = ['iphone', 'ipad'];

const FEATURE_DEVICES: Record<SettingsFeature, readonly DeviceKind[]> = {
  dictation: DESKTOP,
  globalHotkey: DESKTOP,
  menuBar: DESKTOP,
  autostart: DESKTOP,
  developer: DESKTOP,
  models: TOUCH,
  callAudio: DESKTOP,
  callAudioUnavailable: TOUCH,
  permissions: ['mac', 'iphone', 'ipad'],
  appleWatch: ['iphone'],
  plans: ['iphone', 'ipad', 'other'],
};

export function settingsFeature(feature: SettingsFeature, device: DeviceKind): boolean {
  return FEATURE_DEVICES[feature].includes(device);
}

/** The mono headings of v5.1's grouped list. */
export type SettingsSection = 'Account' | 'Processing' | 'Meetings' | 'Privacy & data' | 'App' | 'Devices';

interface GroupDef {
  key: SettingsGroupKey;
  section: SettingsSection;
  /** The row's label in the list (the prototype's `settingsRows`). */
  label: string;
  /** The page's heading, when it differs from the row (Announce opens "General"). */
  title?: string;
  flag?: keyof SettingsFlags;
  feature?: SettingsFeature;
}

// Account (sign in, plan, usage), Processing (where meetings are written up; the models on a touch device),
// Meetings (Recording: language and announce; Calendar & reminders; Permissions; Send to), Privacy & data,
// App (Appearance, About) and Devices (Apple Watch, Developer, desktop only). The same grouping as the native app.
const GROUPS: readonly GroupDef[] = [
  { key: 'account', section: 'Account', label: 'Account', flag: 'skjaldCloud', feature: 'plans' },
  { key: 'cloud', section: 'Processing', label: 'Process meetings', flag: 'skjaldCloud' },
  { key: 'models', section: 'Processing', label: 'Models', feature: 'models' },
  { key: 'general', section: 'Meetings', label: 'Recording' },
  { key: 'calendar', section: 'Meetings', label: 'Calendar & reminders' },
  { key: 'permissions', section: 'Meetings', label: 'Permissions', feature: 'permissions' },
  { key: 'destinations', section: 'Meetings', label: 'Send to' },
  { key: 'privacy', section: 'Privacy & data', label: 'Privacy' },
  { key: 'appearance', section: 'App', label: 'Appearance' },
  { key: 'about', section: 'App', label: 'About' },
  { key: 'watch', section: 'Devices', label: 'Apple Watch', flag: 'appleWatch', feature: 'appleWatch' },
  { key: 'developer', section: 'Devices', label: 'Mac', feature: 'developer' },
];

interface SubPageDef {
  key: SettingsSubKey;
  parent: SettingsGroupKey;
  label: string;
  flag?: keyof SettingsFlags;
}

const SUB_PAGES: readonly SubPageDef[] = [
  { key: 'language', parent: 'general', label: 'Language' },
  { key: 'notifications', parent: 'calendar', label: 'Reminders' },
  { key: 'erase', parent: 'privacy', label: 'Remove a person', flag: 'privacyTools' },
  { key: 'record', parent: 'privacy', label: 'Processing record', flag: 'privacyTools' },
];

export interface SettingsRowItem {
  key: SettingsGroupKey;
  label: string;
  section: SettingsSection;
}

/** The rows of the list in order for this device and these flags. */
export function settingsRows(device: DeviceKind, flags: SettingsFlags = SETTINGS_FLAGS): SettingsRowItem[] {
  return GROUPS.filter((g) => groupAvailable(g, flags, device)).map((g) => ({
    key: g.key,
    label: g.label,
    section: g.section,
  }));
}

/** The rows grouped under their headings, in list order. */
export function settingsSections(
  device: DeviceKind,
  flags: SettingsFlags = SETTINGS_FLAGS,
): { section: SettingsSection; rows: SettingsRowItem[] }[] {
  const out: { section: SettingsSection; rows: SettingsRowItem[] }[] = [];
  for (const row of settingsRows(device, flags)) {
    const last = out[out.length - 1];
    if (last && last.section === row.section) last.rows.push(row);
    else out.push({ section: row.section, rows: [row] });
  }
  return out;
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
  if (sub) return !sub.flag || !!flags[sub.flag];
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

/** "90 days", or "Keep": how long the recordings stay. */
export function privacyValue(audio: RetentionPeriod): string {
  switch (audio) {
    case '7d':
      return '7 days';
    case '30d':
      return '30 days';
    case '90d':
      return '90 days';
    case 'keep':
      return 'Keep';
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
  '/settings/notifications': 'notifications',
  '/settings/destinations': 'destinations',
  '/settings/developer': 'developer',
  '/settings/retention': 'privacy',
  '/settings/privacy': 'privacy',
  '/settings/cloud': 'cloud',
  '/settings/account': 'account',
};

function withoutTrailingSlash(pathname: string): string {
  return pathname.length > 1 ? pathname.replace(/\/+$/, '') : pathname;
}

/** True when the settings shell draws this route itself (the iPhone's top bar steps aside). */
export function isSettingsShellPath(pathname: string): boolean {
  const path = withoutTrailingSlash(pathname);
  return path === '/settings' || path in SETTINGS_ROUTE_PAGES;
}
