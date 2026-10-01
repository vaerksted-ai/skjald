import { describe, expect, test } from 'bun:test';

import {
  COPY_TOAST,
  deliveryMessage,
  destinationRow,
  exportToast,
  offersAddDestination,
  sendRows,
  sendingMessage,
  shortUrl,
} from '../../src/components/session/shareState';
import type { Delivery, Destination } from '../../src/services/sessionService';

function destination(over: Partial<Destination> = {}): Destination {
  return {
    id: 'w1',
    name: 'Pipedrive',
    url: 'https://hooks.pipedrive.com/v1/abc/skjald',
    send_transcript: false,
    send_consent: false,
    auto_tag: null,
    enabled: true,
    last_result: null,
    ...over,
  };
}

function delivery(status: string): Delivery {
  return {
    id: 'd1',
    webhook_id: 'w1',
    event_type: 'outcome',
    status,
    attempt_count: 1,
    max_attempts: 5,
    last_error: null,
    response_status_code: status === 'success' ? 200 : 500,
    updated_at: '2026-09-27T10:00:00Z',
    delivered_at: null,
    meeting_id: 'm1',
  };
}

describe('sendRows', () => {
  test('without destinations it is Mail, PDF, Word and Copy, in the prototype order', () => {
    expect(sendRows([], false).map((r) => r.label)).toEqual(['Mail', 'PDF', 'Word', 'Copy']);
  });

  test('a destination shows by its own name, with its host as the note', () => {
    const row = destinationRow(destination());
    expect(row).toMatchObject({ kind: 'destination', label: 'Pipedrive', sub: 'hooks.pipedrive.com' });
  });

  test('Notion and Slack webhooks come first, in that order, then the others as configured', () => {
    const rows = sendRows(
      [
        destination({ id: 'a', name: 'Pipedrive' }),
        destination({ id: 'b', name: 'Slack #sales' }),
        destination({ id: 'c', name: 'Notion page' }),
        destination({ id: 'd', name: 'Maskin' }),
      ],
      false,
    );
    expect(rows.map((r) => r.label)).toEqual([
      'Mail',
      'Notion page',
      'Slack #sales',
      'Pipedrive',
      'Maskin',
      'PDF',
      'Word',
      'Copy',
    ]);
  });

  test('a disabled destination is left out', () => {
    expect(sendRows([destination({ enabled: false })], false).map((r) => r.kind)).toEqual(['mail', 'pdf', 'docx', 'copy']);
  });

  test('the PDF row says "consent record" only when there is one', () => {
    expect(sendRows([], true).find((r) => r.kind === 'pdf')?.sub).toBe('consent record');
    expect(sendRows([], false).find((r) => r.kind === 'pdf')?.sub).toBe('');
  });
});

describe('offersAddDestination', () => {
  test('is true until a Notion or Slack webhook exists', () => {
    expect(offersAddDestination([])).toBe(true);
    expect(offersAddDestination([destination({ name: 'Pipedrive' })])).toBe(true);
    expect(offersAddDestination([destination({ name: 'Slack' })])).toBe(false);
    expect(offersAddDestination([destination({ name: 'notion' })])).toBe(false);
    expect(offersAddDestination([destination({ name: 'Slack', enabled: false })])).toBe(true);
  });
});

describe('messages', () => {
  test('a delivered send says Sent to, a failed one says it will keep trying', () => {
    expect(deliveryMessage(delivery('success'), 'Slack')).toEqual({ ok: true, text: 'Sent to Slack' });
    expect(deliveryMessage(delivery('failed'), 'Slack')).toEqual({
      ok: false,
      text: 'Slack did not get it yet. I will keep trying.',
    });
    expect(deliveryMessage(delivery('pending'), 'Slack').ok).toBe(false);
  });

  test('sending, copied and file toasts', () => {
    expect(sendingMessage(destinationRow(destination({ name: 'Notion' })))).toBe('Sending to Notion…');
    expect(COPY_TOAST).toBe('Copied');
    expect(exportToast(1)).toBe('Saved to Downloads');
    expect(exportToast(0)).toBe('Shared');
  });
});

describe('shortUrl', () => {
  test('keeps the host, and the first and last path segment', () => {
    expect(shortUrl('https://hooks.pipedrive.com')).toBe('hooks.pipedrive.com');
    expect(shortUrl('https://hooks.pipedrive.com/v1/skjald')).toBe('hooks.pipedrive.com/v1/skjald');
    expect(shortUrl('https://hooks.pipedrive.com/v1/abc/def/skjald')).toBe('hooks.pipedrive.com/v1/…/skjald');
    expect(shortUrl('not a url')).toBe('not a url');
  });
});
