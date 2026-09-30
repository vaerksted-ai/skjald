import type { Delivery, Destination } from '@/services/sessionService';

/**
 * The Send popover's rows and wording (design handoff v5, "Send popover"), kept
 * free of React so they can be tested on their own. One tap on a row sends; the
 * result is a toast, not a state on the row.
 */

/** "hooks.pipedrive.com/v1/…/skjald" - host, first and last path segment. */
export function shortUrl(url: string): string {
  try {
    const u = new URL(url);
    const parts = u.pathname.split('/').filter(Boolean);
    if (parts.length === 0) return u.host;
    if (parts.length <= 2) return `${u.host}/${parts.join('/')}`;
    return `${u.host}/${parts[0]}/…/${parts[parts.length - 1]}`;
  } catch {
    return url;
  }
}

function hostOf(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export type SendKind = 'mail' | 'pdf' | 'docx' | 'copy' | 'destination';

/** One line in the popover. A destination row carries the destination it sends to. */
export interface SendRow {
  key: string;
  kind: SendKind;
  label: string;
  /** The mono note at the row's right edge. */
  sub: string;
  destination?: Destination;
}

/** Notion and Slack are not integrations of ours: they are webhooks the person named so. Matched by name. */
const KNOWN_DESTINATIONS = ['notion', 'slack'];

function knownRank(d: Destination): number {
  const name = d.name.toLowerCase();
  const at = KNOWN_DESTINATIONS.findIndex((known) => name.includes(known));
  return at < 0 ? KNOWN_DESTINATIONS.length : at;
}

/** A destination row: its name, and where it goes ("webhook" is the kind; the host is the note). */
export function destinationRow(d: Destination): SendRow {
  return { key: `destination:${d.id}`, kind: 'destination', label: d.name, sub: hostOf(d.url), destination: d };
}

/**
 * The rows, in the prototype's order: Mail, the destinations (Notion and Slack first when
 * the person has webhooks by those names), PDF, Word, Copy. Disabled destinations are left out.
 */
export function sendRows(destinations: readonly Destination[], hasConsent: boolean): SendRow[] {
  const enabled = destinations
    .filter((d) => d.enabled)
    .map((d, i) => ({ d, i }))
    .sort((a, b) => knownRank(a.d) - knownRank(b.d) || a.i - b.i)
    .map(({ d }) => destinationRow(d));
  return [
    { key: 'mail', kind: 'mail', label: 'Mail', sub: 'recap' },
    ...enabled,
    { key: 'pdf', kind: 'pdf', label: 'PDF', sub: hasConsent ? 'consent record' : '' },
    { key: 'docx', kind: 'docx', label: 'Word', sub: '' },
    { key: 'copy', kind: 'copy', label: 'Copy', sub: 'text' },
  ];
}

/** True when there is no Notion or Slack webhook, so the popover offers to add a destination. */
export function offersAddDestination(destinations: readonly Destination[]): boolean {
  return !destinations.some((d) => d.enabled && knownRank(d) < KNOWN_DESTINATIONS.length);
}

/** The line while a destination's first attempt is running. */
export function sendingMessage(row: SendRow): string {
  return `Sending to ${row.label}…`;
}

/** The toast after a webhook's first attempt: delivered, or not yet (the app keeps trying for 24 h). */
export function deliveryMessage(delivery: Delivery, name: string): { ok: boolean; text: string } {
  return delivery.status === 'success'
    ? { ok: true, text: `Sent to ${name}` }
    : { ok: false, text: `${name} did not get it yet. I will keep trying.` };
}

/** A file to save: the Word or PDF export. */
export type FileFormat = 'pdf' | 'docx';

/** The toast after a file export: it went to Downloads, or to the system share sheet. */
export function exportToast(savedFiles: number): string {
  return savedFiles > 0 ? 'Saved to Downloads' : 'Shared';
}

/** The toast after Mail: a draft was opened, nothing was sent. */
export const MAIL_TOAST = 'Opened in Mail';

/** The toast after Copy. */
export const COPY_TOAST = 'Copied';

/** How long the toast stays (README: 2.2 s). */
export const TOAST_MS = 2200;
