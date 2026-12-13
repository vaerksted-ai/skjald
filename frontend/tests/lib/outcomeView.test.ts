import { describe, expect, test } from 'bun:test';

import {
  doubtPrompt,
  fixedConfirmation,
  freeGuesses,
  linesToFix,
  looksLikeName,
  outcomeText,
  outcomeWhen,
  pickDoubt,
  shareLabel,
  talkLabel,
  voiceTone,
} from '../../src/components/session/outcomeView';
import { gapLength, transcriptRows } from '../../src/components/session/transcriptRows';
import type { SessionLine, SessionView } from '../../src/services/sessionService';

function line(over: Partial<SessionLine> = {}): SessionLine {
  return {
    id: 'l1',
    t: 10,
    end: 12,
    speakerId: 's1',
    speakerName: 'Mette',
    text: 'We spoke to Bergman about it.',
    edited: false,
    confidence: 0.9,
    lowConfidence: false,
    uncertainWord: null,
    ...over,
  };
}

describe('outcomeWhen', () => {
  test('is the weekday, the date and the length in minutes', () => {
    expect(outcomeWhen('2026-09-27T10:00:00', 52 * 60)).toBe('Sunday 27 September · 52 min');
  });

  test('rounds to whole minutes, at least one, and leaves the length out when unknown', () => {
    expect(outcomeWhen('2026-09-27T10:00:00', 20)).toBe('Sunday 27 September · 1 min');
    expect(outcomeWhen('2026-09-27T10:00:00', null)).toBe('Sunday 27 September');
    expect(outcomeWhen('2026-09-27T10:00:00', 0)).toBe('Sunday 27 September');
  });
});

describe('pickDoubt', () => {
  test('is the lowest-confidence uncorrected line that names its word', () => {
    const lines = [
      line({ id: 'a', lowConfidence: true, confidence: 0.5, uncertainWord: 'Bergman', t: 20 }),
      line({ id: 'b', lowConfidence: true, confidence: 0.3, uncertainWord: 'Berkman', t: 33 }),
      line({ id: 'c', lowConfidence: true, confidence: 0.1, uncertainWord: null }),
      line({ id: 'd', lowConfidence: true, confidence: 0.05, uncertainWord: 'Corrected', edited: true }),
    ];
    expect(pickDoubt(lines)).toMatchObject({ lineId: 'b', word: 'Berkman', t: 33 });
  });

  test('is null when nothing is in doubt', () => {
    expect(pickDoubt([line()])).toBeNull();
    expect(pickDoubt([])).toBeNull();
  });

  test('ties go to the earlier line', () => {
    const lines = [
      line({ id: 'a', lowConfidence: true, confidence: 0.4, uncertainWord: 'Anna' }),
      line({ id: 'b', lowConfidence: true, confidence: 0.4, uncertainWord: 'Anders' }),
    ];
    expect(pickDoubt(lines)?.lineId).toBe('a');
  });
});

describe('doubt wording', () => {
  test('a capitalised word in the middle of a line is a name', () => {
    expect(looksLikeName('Bergman', 'We spoke to Bergman about it.')).toBe(true);
    expect(looksLikeName('Bergman', 'Bergman called.')).toBe(false);
    expect(looksLikeName('price', 'The price holds.')).toBe(false);
  });

  test('the prompt names the moment and leads into the options', () => {
    expect(doubtPrompt({ lineId: 'a', t: 1988, word: 'Bergman', text: 'We spoke to Bergman about it.' })).toBe(
      'One name I was not sure about at 33:08. Did you mean',
    );
    expect(doubtPrompt({ lineId: 'a', t: null, word: 'lead', text: 'The lead time.' })).toBe(
      'One word I was not sure about. Did you mean',
    );
  });

  test('the confirmation is the design copy', () => {
    expect(fixedConfirmation('Bergman & Co')).toBe('Fixed. It is Bergman & Co everywhere now, and I will remember it.');
  });
});

describe('linesToFix', () => {
  test('is every uncorrected line that doubted the same word, whatever its case', () => {
    const lines = [
      line({ id: 'a', lowConfidence: true, uncertainWord: 'Bergman' }),
      line({ id: 'b', lowConfidence: true, uncertainWord: 'bergman' }),
      line({ id: 'c', lowConfidence: true, uncertainWord: 'Bergman', edited: true }),
      line({ id: 'd', lowConfidence: true, uncertainWord: 'Other' }),
      line({ id: 'e' }),
    ];
    expect(linesToFix(lines, 'Bergman').map((l) => l.id)).toEqual(['a', 'b']);
  });
});

describe('Who spoke', () => {
  test('the share is a whole percent, clamped', () => {
    expect(shareLabel(0.42)).toBe('42%');
    expect(shareLabel(0.004)).toBe('0%');
    expect(shareLabel(1.4)).toBe('100%');
  });

  test('dots cycle pink, violet, cyan', () => {
    expect([0, 1, 2, 3].map(voiceTone)).toEqual(['bg-pink', 'bg-[#7A4BFF]', 'bg-cyan', 'bg-pink']);
  });

  test('calendar guesses skip names already given, and stop at three', () => {
    const voices = [
      { name: 'Mette', named: true },
      { name: 'Speaker 2', named: false },
    ];
    expect(freeGuesses(voices, ['mette', 'Jonas', 'Anders', 'Bergman', 'Karin'])).toEqual(['Jonas', 'Anders', 'Bergman']);
    expect(freeGuesses(voices, [])).toEqual([]);
  });
});

describe('outcomeText', () => {
  const session = {
    title: 'Price holds if we ship in two parts',
    startedAt: '2026-09-27T10:00:00',
    duration: 52 * 60,
    outcome: {
      status: 'completed',
      summary: 'The customer wanted the lead time down.',
      decisions: [{ t: 10, text: 'Price stays.' }],
      actions: [
        { t: null, text: 'Send the summary' },
        { t: null, text: 'Book the board', owner: 'Mette', done: true },
      ],
      error: null,
    },
  } as unknown as SessionView;

  test('is title, date line, lede, Decided and To do, with ticks', () => {
    expect(outcomeText(session)).toBe(
      [
        'Price holds if we ship in two parts',
        'Sunday 27 September · 52 min',
        '',
        'The customer wanted the lead time down.',
        '',
        'Decided',
        '- Price stays.',
        '',
        'To do',
        '- [ ] Send the summary',
        '- [x] Book the board · Mette',
      ].join('\n'),
    );
  });

  test('keeps topic groups as headings with bullets', () => {
    const grouped = {
      ...session,
      outcome: {
        ...session.outcome,
        decisions: [],
        actions: [],
        sections: [{ heading: 'Direction', items: [{ t: 130, text: 'Build a studio.' }, { t: null, text: 'Buy, not build.' }] }],
      },
    } as unknown as SessionView;
    expect(outcomeText(grouped)).toBe(
      ['Price holds if we ship in two parts', 'Sunday 27 September · 52 min', '', 'Direction', '- Build a studio.', '- Buy, not build.'].join('\n'),
    );
  });

  test('leaves out what there is not', () => {
    const bare = { ...session, outcome: { ...session.outcome, summary: '', decisions: [], actions: [] } } as SessionView;
    expect(outcomeText(bare)).toBe('Price holds if we ship in two parts\nSunday 27 September · 52 min');
  });
});

describe('transcriptRows', () => {
  test('places a gap where it happened, and the tail after the last line', () => {
    const rows = transcriptRows({
      lines: [line({ id: 'a', t: 5 }), line({ id: 'b', t: 60 })],
      extras: {
        consent: null,
        markers: [],
        notes: [],
        gaps: [
          { t: 30, duration: 100, reason: 'call' },
          { t: 90, duration: 40, reason: 'paused' },
        ],
      },
    } as unknown as SessionView);
    expect(rows.map((r) => (r.kind === 'line' ? r.line.id : r.label))).toEqual([
      'a',
      'Gap · 1 min 40 · call',
      'b',
      'Gap · 40 s · paused',
    ]);
    expect(rows[0]).toMatchObject({ kind: 'line', next: 60 });
  });

  test('gap lengths', () => {
    expect(gapLength(40)).toBe('40 s');
    expect(gapLength(120)).toBe('2 min');
    expect(gapLength(100)).toBe('1 min 40');
  });
});

describe('talkLabel', () => {
  test('minutes from the share and the meeting length', () => {
    expect(talkLabel(0.41, 2670)).toBe('18 min · 41%');
  });
  test('under a minute, and no length', () => {
    expect(talkLabel(0.01, 2670)).toBe('<1 min · 1%');
    expect(talkLabel(0.42, null)).toBe('42%');
  });
});
