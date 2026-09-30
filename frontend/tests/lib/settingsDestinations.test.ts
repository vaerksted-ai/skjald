import { describe, expect, test } from 'bun:test';

import type { Destination } from '../../src/services/sessionService';
import {
  destinationDetail,
  destinationKindLine,
  NO_DESTINATIONS,
  SEND_TO_INTRO,
  lastSendFailure,
  localApiAddress,
  localApiDescription,
  maskinDescription,
  maskinDestination,
  ruleChoices,
  ruleLabel,
  ruleSelection,
  webhooksDescription,
} from '../../src/components/settings/destinations';

function destination(patch: Partial<Destination>): Destination {
  return {
    id: 'a',
    name: 'Pipedrive',
    url: 'https://hooks.pipedrive.com/v1/abc/skjald',
    send_transcript: true,
    send_consent: true,
    auto_tag: null,
    enabled: true,
    last_result: null,
    ...patch,
  };
}

const failed = (status: string, code: number | null): NonNullable<Destination['last_result']> => ({
  ok: false,
  status,
  response_status_code: code,
  last_error: null,
  attempt_count: 1,
  max_attempts: 5,
  at: '2026-07-28T10:00:00Z',
});

describe('webhooksDescription', () => {
  test('is the prototype sentence, with a tap on a touch screen', () => {
    expect(webhooksDescription(false)).toBe(
      'Where an outcome can go when you send it. A tag can send on its own; everything else waits for a click. Audio never travels.',
    );
    expect(webhooksDescription(true)).toContain('waits for a tap.');
  });
});

describe('ruleLabel', () => {
  test('reads as the prototype does', () => {
    expect(ruleLabel('Roadmap')).toBe('Automatic for Roadmap');
    expect(ruleLabel(null)).toBe('Ask each time');
  });
});

describe('destinationDetail', () => {
  test('is the short URL and what is sent', () => {
    expect(destinationDetail(destination({}))).toEqual({
      text: 'hooks.pipedrive.com/v1/…/skjald · Outcome + transcript',
      failed: false,
    });
    expect(destinationDetail(destination({ send_transcript: false })).text).toEndWith('· Outcome');
  });

  test('adds the failure while the app keeps retrying, and after', () => {
    expect(destinationDetail(destination({ last_result: failed('pending', 502) }))).toEqual({
      text: 'hooks.pipedrive.com/v1/…/skjald · Outcome + transcript · last send failed 502, retrying',
      failed: true,
    });
    expect(lastSendFailure(destination({ last_result: failed('failed', null) }))).toBe(
      'last send failed, no more retries',
    );
  });

  test('a send that arrived is not a failure', () => {
    const ok = { ...failed('success', 200), ok: true };
    expect(lastSendFailure(destination({ last_result: ok }))).toBeNull();
  });
});

describe('ruleChoices', () => {
  const pipedrive = destination({ id: 'p', name: 'Pipedrive', auto_tag: 'Bergman' });
  const maskin = destination({ id: 'm', name: 'Maskin', auto_tag: 'Roadmap' });
  const all = [maskin, pipedrive];
  const tags = ['Roadmap', 'Bergman', 'Werkstatt'];

  test('starts with Ask each time, then every tag', () => {
    const choices = ruleChoices(pipedrive, all, tags);
    expect(choices.map((c) => c.value)).toEqual(['', 'Roadmap', 'Bergman', 'Werkstatt']);
    expect(choices[0].label).toBe('Ask each time');
    expect(choices[1].label).toBe('Automatic for Roadmap');
  });

  test("a tag another destination holds says whose rule it takes over", () => {
    const roadmap = ruleChoices(pipedrive, all, tags).find((c) => c.value === 'Roadmap');
    expect(roadmap?.note).toBe('Now automatic for Maskin. Choosing it moves the rule here.');
  });

  test('the destination\'s own tag and a free tag do not warn', () => {
    const choices = ruleChoices(pipedrive, all, tags);
    expect(choices.find((c) => c.value === 'Bergman')?.note).not.toContain('moves');
    expect(choices.find((c) => c.value === 'Werkstatt')?.note).toBe(
      'Sends every Werkstatt session as soon as its outcome is written.',
    );
  });

  test('matches tags without regard to case', () => {
    const lower = destination({ id: 'z', name: 'Zapier', auto_tag: 'roadmap' });
    const roadmap = ruleChoices(pipedrive, [lower, pipedrive], tags).find((c) => c.value === 'Roadmap');
    expect(roadmap?.note).toContain('Zapier');
  });

  test('keeps a tag the list no longer has, so the choice stays visible', () => {
    const gone = destination({ auto_tag: 'Hiring' });
    expect(ruleChoices(gone, [gone], tags).map((c) => c.value)).toEqual(['', 'Hiring', 'Roadmap', 'Bergman', 'Werkstatt']);
  });

  test('the selection is the tag as the list spells it, or none', () => {
    expect(ruleSelection(destination({ auto_tag: 'roadmap' }), tags)).toBe('Roadmap');
    expect(ruleSelection(destination({ auto_tag: null }), tags)).toBe('');
    expect(ruleSelection(destination({ auto_tag: 'Hiring' }), tags)).toBe('Hiring');
  });
});

describe('Maskin', () => {
  test('is found by name, as the share menu finds it', () => {
    const maskin = destination({ id: 'm', name: 'Maskin' });
    expect(maskinDestination([destination({}), maskin])).toBe(maskin);
    expect(maskinDestination([destination({})])).toBeNull();
  });

  test('a connected Maskin says where it lives and what it gets', () => {
    const maskin = destination({ name: 'Maskin', url: 'https://vaerksted.maskin.io/hooks/skjald' });
    expect(maskinDescription(maskin)).toBe(
      'Connected · vaerksted.maskin.io/hooks/skjald. Actions and decisions become agent tasks; text only, never the audio.',
    );
  });

  test('a Maskin whose last send failed says so', () => {
    const maskin = destination({ name: 'Maskin', url: 'https://vaerksted.maskin.io/hooks/skjald', last_result: failed('pending', 502) });
    expect(maskinDescription(maskin)).toEndWith('Last send failed 502, retrying.');
  });

  test('no Maskin is the prototype\'s not-connected line', () => {
    expect(maskinDescription(null)).toBe(
      'Not connected. Actions and decisions from an outcome can become agent tasks in your Maskin workspace.',
    );
  });
});

describe('developer rows', () => {
  test('the local API is loopback everywhere', () => {
    expect(localApiAddress(4757)).toBe('http://127.0.0.1:4757');
    expect(localApiDescription('mac')).toBe('A localhost API for scripts on this machine.');
    expect(localApiDescription('iphone')).toBe('A localhost API for other apps on this iPhone.');
  });
});

describe('Send to copy', () => {
  test('intro and empty state are the prototype\'s', () => {
    expect(SEND_TO_INTRO).toBe('Every finished outcome goes to the places switched on. Audio is never sent to them.');
    expect(NO_DESTINATIONS.title).toBe('No apps connected.');
    expect(NO_DESTINATIONS.action).toBe('Add a webhook');
  });

  test('Maskin and Pipedrive get the prototype\'s line, others none', () => {
    expect(destinationKindLine(destination({ name: 'Maskin' }))).toBe('Actions become agent tasks');
    expect(destinationKindLine(destination({}))).toBe('Webhook, outcome and transcript');
    expect(destinationKindLine(destination({ send_transcript: false }))).toBe('Webhook, outcome only');
    expect(destinationKindLine(destination({ name: 'Zapier' }))).toBeNull();
  });
});
