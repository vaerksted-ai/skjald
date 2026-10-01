import type { DeviceKind } from '../../hooks/usePlatform';
import type { Destination } from '../../services/sessionService';
import { shortUrl } from '../session/shareState';
import { settingsDeviceName } from './model';

/**
 * The wording of Settings > Connections > "Webhooks and local API" and the Maskin row (design
 * handoff v4, prototype `connections` and `advanced`). Pure, so it can be tested without a DOM.
 *
 * The data model is the app's own, not the prototype's blind cycle: a destination sends for at
 * most one tag, and a tag belongs to at most one destination (a unique index in the core). Giving
 * a tag to a second destination moves the rule, so the picker says so before it does.
 */

/** The Webhooks card's description; the prototype says "click", a touch screen says "tap". */
export function webhooksDescription(touch: boolean): string {
  return `Where an outcome can go when you send it. A tag can send on its own; everything else waits for a ${touch ? 'tap' : 'click'}. Audio never travels.`;
}

/** "Automatic for Roadmap", or "Ask each time": the button on each destination row. */
export function ruleLabel(tag: string | null): string {
  return tag ? `Automatic for ${tag}` : 'Ask each time';
}

export function whatIsSent(d: Pick<Destination, 'send_transcript'>): string {
  return d.send_transcript ? 'Outcome + transcript' : 'Outcome';
}

/** "last send failed 502, retrying" (or ", no more retries" once the 24 h of retries are spent), else null. */
export function lastSendFailure(d: Pick<Destination, 'last_result'>): string | null {
  const last = d.last_result;
  if (!last || last.ok) return null;
  const code = last.response_status_code ? ` ${last.response_status_code}` : '';
  return `last send failed${code}, ${last.status === 'pending' ? 'retrying' : 'no more retries'}`;
}

/** "hooks.pipedrive.com/v1/…/skjald · Outcome + transcript", plus the failure when the newest send did not arrive. */
export function destinationDetail(d: Destination): { text: string; failed: boolean } {
  const base = `${shortUrl(d.url)} · ${whatIsSent(d)}`;
  const failure = lastSendFailure(d);
  return failure ? { text: `${base} · ${failure}`, failed: true } : { text: base, failed: false };
}

/**
 * The prototype's short line for the destinations it names ("Actions become agent tasks" for
 * Maskin, "Webhook, outcome and transcript" for a Pipedrive-style webhook); null for any other.
 */
export function destinationKindLine(d: Pick<Destination, 'name' | 'send_transcript'>): string | null {
  const name = d.name.toLowerCase();
  if (name.includes('maskin')) return 'Actions become agent tasks';
  if (name.includes('pipedrive')) return d.send_transcript ? 'Webhook, outcome and transcript' : 'Webhook, outcome only';
  return null;
}

/** Shown in Send to, and Send, when no destination exists: what is missing, why it is fine, the one next step. */
export const NO_DESTINATIONS = {
  title: 'No apps connected.',
  body: 'Add a webhook or connect Maskin to send an outcome with one tap. Copy and PDF work without.',
  action: 'Add a webhook',
  secondary: 'Copy the outcome',
} as const;

/** Send to's intro (prototype). */
export const SEND_TO_INTRO = 'Every finished outcome goes to the places switched on. Audio is never sent to them.';

export interface RuleChoice {
  /** The tag, or '' for "Ask each time". */
  value: string;
  label: string;
  note?: string;
}

const sameTag = (a: string | null | undefined, b: string) => !!a && a.toLowerCase() === b.toLowerCase();

/**
 * What a destination's rule button offers: "Ask each time", then every tag that exists. A tag
 * another destination sends for says whose rule it would take over. The destination's own tag is
 * offered even if the tag list no longer has it, so the current choice is always visible.
 */
export function ruleChoices(current: Destination, all: readonly Destination[], tags: readonly string[]): RuleChoice[] {
  const names = current.auto_tag && !tags.some((t) => sameTag(current.auto_tag, t)) ? [current.auto_tag, ...tags] : tags;
  return [
    { value: '', label: ruleLabel(null), note: 'Nothing is sent until you press Share.' },
    ...names.map((tag): RuleChoice => {
      const holder = all.find((d) => d.id !== current.id && sameTag(d.auto_tag, tag));
      return holder
        ? { value: tag, label: ruleLabel(tag), note: `Now automatic for ${holder.name}. Choosing it moves the rule here.` }
        : { value: tag, label: ruleLabel(tag), note: `Sends every ${tag} session as soon as its outcome is written.` };
    }),
  ];
}

/** The choice the destination has now: its tag as the list spells it, or '' for none. */
export function ruleSelection(current: Destination, tags: readonly string[]): string {
  if (!current.auto_tag) return '';
  return tags.find((t) => sameTag(current.auto_tag, t)) ?? current.auto_tag;
}

/** Maskin is a first-class app (README): the destination the share menu already treats as Maskin. */
export function maskinDestination(all: readonly Destination[]): Destination | null {
  return all.find((d) => d.name.toLowerCase().includes('maskin')) ?? null;
}

const MASKIN_PROMISE = 'Actions and decisions become agent tasks; text only, never the audio.';

export function maskinDescription(d: Destination | null): string {
  if (!d) return 'Not connected. Actions and decisions from an outcome can become agent tasks in your Maskin workspace.';
  const failure = lastSendFailure(d);
  const line = `Connected · ${shortUrl(d.url)}. ${MASKIN_PROMISE}`;
  return failure ? `${line} ${failure[0].toUpperCase()}${failure.slice(1)}.` : line;
}

/** The local API's address, always loopback. */
export function localApiAddress(port: number): string {
  return `http://127.0.0.1:${port}`;
}

/** The Local API card's note. The API is loopback only on every device, so the phone gets no Wi-Fi claim. */
export function localApiDescription(device: DeviceKind): string {
  return device === 'iphone' || device === 'ipad'
    ? `A localhost API for other apps on this ${settingsDeviceName(device)}.`
    : 'A localhost API for scripts on this machine.';
}
