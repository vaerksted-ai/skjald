import { describe, expect, test } from 'bun:test';

import type { Delivery, Destination } from '../../src/services/sessionService';
import {
  copyStateLabel,
  destinationKind,
  exportToast,
  rowStateLabel,
  rowSubtitle,
  rowsFromHistory,
  rowsReducer,
  settledRow,
  shareNote,
  shortUrl,
  unsentDelivery,
} from '../../src/components/session/shareState';

function destination(over: Partial<Destination> = {}): Destination {
  return {
    id: 'w1',
    name: 'Pipedrive',
    url: 'https://hooks.pipedrive.com/v1/abc/skjald',
    send_transcript: true,
    send_consent: false,
    auto_tag: null,
    enabled: true,
    last_result: null,
    ...over,
  };
}

function delivery(over: Partial<Delivery> = {}): Delivery {
  return {
    id: 'd1',
    webhook_id: 'w1',
    event_type: 'outcome',
    status: 'success',
    attempt_count: 1,
    max_attempts: 48,
    last_error: null,
    response_status_code: 200,
    updated_at: '2026-07-28T14:53:07Z',
    delivered_at: '2026-07-28T14:53:07Z',
    meeting_id: 'm1',
    ...over,
  };
}

describe('destinationKind', () => {
  test('is built from the destination when it is not Maskin', () => {
    expect(destinationKind(destination())).toBe('Outcome + transcript · hooks.pipedrive.com');
    expect(destinationKind(destination({ send_transcript: false }))).toBe('Outcome · hooks.pipedrive.com');
  });

  test('is the product line only for a destination named Maskin', () => {
    expect(destinationKind(destination({ name: 'Maskin', url: 'https://vaerksted.maskin.io/hooks/skjald' }))).toBe(
      'Actions become agent tasks',
    );
    expect(destinationKind(destination({ name: 'Værksted maskin' }))).toBe('Actions become agent tasks');
  });

  test('falls back to the raw url when it does not parse', () => {
    expect(destinationKind(destination({ url: 'not a url' }))).toBe('Outcome + transcript · not a url');
  });
});

describe('rowSubtitle', () => {
  const idle = { kind: 'idle' } as const;

  test('says the tag rule when the session tag is the destination auto tag, ignoring case', () => {
    const d = destination({ auto_tag: 'roadmap' });
    expect(rowSubtitle(d, 'Roadmap', idle, false)).toBe(
      'Outcome + transcript · hooks.pipedrive.com · sends Roadmap automatically',
    );
    expect(rowSubtitle(d, 'Bergman', idle, false)).toBe('Outcome + transcript · hooks.pipedrive.com');
    expect(rowSubtitle(d, null, idle, false)).toBe('Outcome + transcript · hooks.pipedrive.com');
  });

  test('a failed row says what came back and how to try again', () => {
    const failed = settledRow(delivery({ status: 'failed', response_status_code: 502 }));
    expect(rowSubtitle(destination(), null, failed, false)).toBe('Did not arrive (502). Click to try again.');
    expect(rowSubtitle(destination(), null, failed, true)).toBe('Did not arrive (502). Tap to try again.');
  });

  test('a failed row without an answer leaves the code out', () => {
    const failed = settledRow(delivery({ status: 'failed', response_status_code: null }));
    expect(rowSubtitle(destination(), null, failed, true)).toBe('Did not arrive. Tap to try again.');
  });
});

describe('row states', () => {
  test('a successful delivery is sent, anything else is failed', () => {
    expect(settledRow(delivery()).kind).toBe('sent');
    expect(settledRow(delivery({ status: 'failed' })).kind).toBe('failed');
    expect(settledRow(delivery({ status: 'pending', attempt_count: 1 })).kind).toBe('failed');
  });

  test('the state word is Sent or Retry, and nothing otherwise', () => {
    expect(rowStateLabel(settledRow(delivery()))).toBe('Sent');
    expect(rowStateLabel(settledRow(delivery({ status: 'failed' })))).toBe('Retry');
    expect(rowStateLabel({ kind: 'idle' })).toBe('');
    expect(rowStateLabel({ kind: 'sending' })).toBe('');
  });

  test('reducer: sending, then settled, then a retry that succeeds', () => {
    let rows = rowsReducer({}, { type: 'sending', id: 'w1' });
    expect(rows.w1).toEqual({ kind: 'sending' });
    rows = rowsReducer(rows, { type: 'settled', id: 'w1', delivery: delivery({ status: 'failed', response_status_code: 502 }) });
    expect(rows.w1?.kind).toBe('failed');
    rows = rowsReducer(rows, { type: 'sending', id: 'w1' });
    rows = rowsReducer(rows, { type: 'settled', id: 'w1', delivery: delivery({ attempt_count: 2 }) });
    expect(rows.w1?.kind).toBe('sent');
  });

  test('reducer: one destination does not touch another', () => {
    const rows = rowsReducer(
      rowsReducer({}, { type: 'settled', id: 'w1', delivery: delivery() }),
      { type: 'sending', id: 'w2' },
    );
    expect(rows.w1?.kind).toBe('sent');
    expect(rows.w2?.kind).toBe('sending');
  });

  test('reducer: load replaces every row', () => {
    const rows = rowsReducer({ w1: { kind: 'sending' } }, { type: 'load', rows: { w2: { kind: 'sending' } } });
    expect(Object.keys(rows)).toEqual(['w2']);
  });
});

describe('rowsFromHistory', () => {
  const dests = [destination(), destination({ id: 'w2', name: 'Maskin' })];

  test('each destination shows its newest send (the list is newest first)', () => {
    const rows = rowsFromHistory(dests, [
      delivery({ id: 'new', status: 'failed', response_status_code: 502 }),
      delivery({ id: 'old' }),
      delivery({ id: 'other', webhook_id: 'w2' }),
    ]);
    expect(rows.w1?.kind).toBe('failed');
    expect(rows.w2?.kind).toBe('sent');
  });

  test('a destination with no send has no row', () => {
    expect(rowsFromHistory(dests, [])).toEqual({});
  });

  test('a send still on its first attempt is sending; one waiting for a retry is failed', () => {
    expect(rowsFromHistory(dests, [delivery({ status: 'pending', attempt_count: 0 })]).w1?.kind).toBe('sending');
    expect(rowsFromHistory(dests, [delivery({ status: 'pending', attempt_count: 2 })]).w1?.kind).toBe('failed');
  });

  test('ignores sends to destinations that are not listed', () => {
    expect(rowsFromHistory(dests, [delivery({ webhook_id: 'gone' })])).toEqual({});
  });
});

describe('unsentDelivery', () => {
  test('has no id, so a retry sends again', () => {
    const d = unsentDelivery('w1', 'm1', new Error('offline'), new Date('2026-07-28T14:53:07Z'));
    expect(d.id).toBe('');
    expect(d.status).toBe('failed');
    expect(d.last_error).toBe('offline');
    expect(d.meeting_id).toBe('m1');
  });

  test('takes a message from anything that was thrown', () => {
    expect(unsentDelivery('w1', 'm1', 'plain string', new Date()).last_error).toBe('plain string');
  });
});

describe('Save a copy wording', () => {
  test('the pressed button says Saved, or Drafted for the email; the others say nothing', () => {
    expect(copyStateLabel({ format: 'pdf', phase: 'done' }, 'pdf')).toBe('Saved');
    expect(copyStateLabel({ format: 'pdf', phase: 'done' }, 'md')).toBe('');
    expect(copyStateLabel({ format: 'mail', phase: 'done' }, 'mail')).toBe('Drafted');
    expect(copyStateLabel({ format: 'pdf', phase: 'busy' }, 'pdf')).toBe('');
    expect(copyStateLabel(null, 'pdf')).toBe('');
  });

  test('the note follows the Names switch', () => {
    expect(shareNote(true, 'iPad')).toBe('Nothing leaves this iPad until you choose where the file goes.');
    expect(shareNote(false, 'iPad')).toBe('Names become Speaker A, B, C — sensible when the file leaves the building.');
  });

  test('the toast says where a file went', () => {
    expect(exportToast(1)).toBe('Saved to Downloads');
    expect(exportToast(0)).toBe('Shared');
  });
});

describe('shortUrl', () => {
  test('keeps the host and the first and last path segment', () => {
    expect(shortUrl('https://hooks.pipedrive.com/v1/abc/skjald')).toBe('hooks.pipedrive.com/v1/…/skjald');
    expect(shortUrl('https://example.com/hook')).toBe('example.com/hook');
    expect(shortUrl('https://example.com')).toBe('example.com');
    expect(shortUrl('nope')).toBe('nope');
  });
});
