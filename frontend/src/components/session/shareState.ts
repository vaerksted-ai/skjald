import type { Delivery, Destination } from '@/services/sessionService';

/**
 * The Share menu's state and wording (design handoff v4, "Share"), kept free of
 * React so the row states and the copy can be tested on their own.
 */

/** One destination row: nothing yet, in flight, delivered, or not delivered (the app keeps retrying for 24 h). */
export type RowState =
  | { kind: 'idle' }
  | { kind: 'sending' }
  | { kind: 'sent'; delivery: Delivery }
  | { kind: 'failed'; delivery: Delivery };

/** Rows by destination id. A destination that is not listed is idle. */
export type Rows = Record<string, RowState>;

export type RowAction =
  | { type: 'load'; rows: Rows }
  | { type: 'sending'; id: string }
  | { type: 'settled'; id: string; delivery: Delivery };

export const IDLE: RowState = { kind: 'idle' };

export function rowOf(rows: Rows, id: string): RowState {
  return rows[id] ?? IDLE;
}

/** What a send that has finished its first attempt (or its wait) shows. */
export function settledRow(delivery: Delivery): RowState {
  return delivery.status === 'success' ? { kind: 'sent', delivery } : { kind: 'failed', delivery };
}

export function rowsReducer(rows: Rows, action: RowAction): Rows {
  switch (action.type) {
    case 'load':
      return action.rows;
    case 'sending':
      return { ...rows, [action.id]: { kind: 'sending' } };
    case 'settled':
      return { ...rows, [action.id]: settledRow(action.delivery) };
  }
}

/**
 * The rows a session already has: each destination shows its newest send. A send
 * whose first attempt is still running shows as sending. `deliveries` is newest
 * first, as `api_list_meeting_sends` returns it.
 */
export function rowsFromHistory(destinations: Destination[], deliveries: Delivery[]): Rows {
  const rows: Rows = {};
  for (const d of destinations) {
    const latest = deliveries.find((delivery) => delivery.webhook_id === d.id);
    if (!latest) continue;
    rows[d.id] =
      latest.status === 'pending' && latest.attempt_count === 0 ? { kind: 'sending' } : settledRow(latest);
  }
  return rows;
}

/** A send that never reached the delivery queue (`id` is empty), so "Retry" sends again instead of retrying it. */
export function unsentDelivery(webhookId: string, meetingId: string, error: unknown, now: Date): Delivery {
  return {
    id: '',
    webhook_id: webhookId,
    event_type: '',
    status: 'failed',
    attempt_count: 0,
    max_attempts: 0,
    last_error: error instanceof Error ? error.message : String(error),
    response_status_code: null,
    updated_at: now.toISOString(),
    delivered_at: null,
    meeting_id: meetingId,
  };
}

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

/**
 * What the destination is, from its own data: "Outcome + transcript · hooks.pipedrive.com".
 * A Maskin destination is recognised by name and gets the product's line.
 */
export function destinationKind(d: Destination): string {
  if (d.name.toLowerCase().includes('maskin')) return 'Actions become agent tasks';
  return `${d.send_transcript ? 'Outcome + transcript' : 'Outcome'} · ${hostOf(d.url)}`;
}

/** True when the session's tag is the one this destination sends on by itself. */
function isAutomatic(d: Destination, tag: string): boolean {
  return !!d.auto_tag && d.auto_tag.toLowerCase() === tag.toLowerCase();
}

/** The row's second line: the kind (and the tag rule), or what went wrong and how to try again. */
export function rowSubtitle(d: Destination, tag: string | null, row: RowState, touch: boolean): string {
  if (row.kind === 'failed') {
    const code = row.delivery.response_status_code;
    return `Did not arrive${code ? ` (${code})` : ''}. ${touch ? 'Tap' : 'Click'} to try again.`;
  }
  const kind = destinationKind(d);
  return tag && isAutomatic(d, tag) ? `${kind} · sends ${tag} automatically` : kind;
}

/** The row's state word at its right edge. */
export function rowStateLabel(row: RowState): string {
  if (row.kind === 'sent') return 'Sent';
  if (row.kind === 'failed') return 'Retry';
  return '';
}

/** A file to save: the Word/PDF/Markdown export, or the email draft. */
export type CopyFormat = 'pdf' | 'docx' | 'md' | 'mail';

export const COPY_FORMATS: { key: CopyFormat; label: string }[] = [
  { key: 'pdf', label: 'PDF' },
  { key: 'docx', label: 'Word' },
  { key: 'md', label: 'Markdown' },
  { key: 'mail', label: 'Email recap' },
];

/** The copy in flight or just made. Only one at a time; changing Names clears it. */
export type CopyState = { format: CopyFormat; phase: 'busy' | 'done' } | null;

/** "Saved" (or "Drafted" for the email) on the button that was pressed; empty on the others. */
export function copyStateLabel(copy: CopyState, format: CopyFormat): string {
  if (!copy || copy.format !== format || copy.phase !== 'done') return '';
  return format === 'mail' ? 'Drafted' : 'Saved';
}

/** The line under the Save a copy buttons; `device` is "iPad", "Mac", "iPhone"… */
export function shareNote(names: boolean, device: string): string {
  return names
    ? `Nothing leaves this ${device} until you choose where the file goes.`
    : 'Names become Speaker A, B, C — sensible when the file leaves the building.';
}

/** The toast after a file export: it went to Downloads, or to the system share sheet. */
export function exportToast(savedFiles: number): string {
  return savedFiles > 0 ? 'Saved to Downloads' : 'Shared';
}
