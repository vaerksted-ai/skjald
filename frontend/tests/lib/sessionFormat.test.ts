import { describe, expect, test } from 'bun:test';

import {
  assignGuesses,
  allSessionsLabel,
  describeMarkers,
  factsParts,
  formatMoment,
  notesMarkersLine,
  speakerAction,
  speakerInitial,
  speakerMeta,
  speakersNamedLine,
  speakersSummary,
  whereItLives,
} from '../../src/components/session/sessionFormat';

describe('formatMoment', () => {
  test('is mm:ss, with hours past the hour', () => {
    expect(formatMoment(0)).toBe('00:00');
    expect(formatMoment(1274.9)).toBe('21:14');
    expect(formatMoment(3725)).toBe('1:02:05');
  });

  test('is empty for an unknown moment', () => {
    expect(formatMoment(null)).toBe('');
    expect(formatMoment(-1)).toBe('');
    expect(formatMoment(Number.NaN)).toBe('');
  });
});

describe('speakersNamedLine', () => {
  test('counts named of separated voices', () => {
    expect(speakersNamedLine(3, 4)).toBe('3 of 4 speakers named');
    expect(speakersNamedLine(0, 2)).toBe('0 of 2 speakers named');
    expect(speakersNamedLine(1, 1)).toBe('1 of 1 speaker named');
  });

  test('says nothing when no voice was separated', () => {
    expect(speakersNamedLine(0, 0)).toBeNull();
  });
});

describe('notesMarkersLine', () => {
  test('joins what there is', () => {
    expect(notesMarkersLine(2, 3)).toBe('2 notes · 3 markers');
    expect(notesMarkersLine(1, 1)).toBe('1 note · 1 marker');
    expect(notesMarkersLine(0, 3)).toBe('3 markers');
    expect(notesMarkersLine(2, 0)).toBe('2 notes');
    expect(notesMarkersLine(0, 0)).toBeNull();
  });
});

describe('factsParts', () => {
  test('lists languages, speakers, then notes and markers', () => {
    expect(
      factsParts({ languages: ['Danish', 'English'], speakersNamed: 3, speakersTotal: 4, notes: 2, markers: 3 }),
    ).toEqual(['Danish, English', '3 of 4 speakers named', '2 notes · 3 markers']);
  });

  test('leaves out what a session lacks', () => {
    expect(factsParts({ languages: [], speakersNamed: 0, speakersTotal: 0, notes: 0, markers: 0 })).toEqual([]);
    expect(factsParts({ languages: ['German'], speakersNamed: 0, speakersTotal: 0, notes: 0, markers: 1 })).toEqual([
      'German',
      '1 marker',
    ]);
  });
});

describe('speaker rows', () => {
  test('summary and meta', () => {
    expect(speakersSummary(3, 4, 'iPad')).toBe(
      '3 of 4 named · separated on this iPad. Name one and it is named in every session.',
    );
    expect(speakerMeta(0.42, 118, true)).toBe('42% of talk · 118 lines');
    expect(speakerMeta(0.31, 86, false)).toBe('31% · 86 lines');
    expect(speakerMeta(0.004, 1, false)).toBe('0% · 1 line');
  });

  test('action and initial', () => {
    expect(speakerAction(true, undefined)).toBe('Clear');
    expect(speakerAction(true, 'Mette')).toBe('Clear');
    expect(speakerAction(false, 'Bergman')).toBe('Name Bergman');
    expect(speakerAction(false, undefined)).toBe('Name');
    expect(speakerInitial('mette', true)).toBe('M');
    expect(speakerInitial('Speaker 3', false)).toBe('3');
    expect(speakerInitial('Speaker D', false)).toBe('D');
  });

  test('calendar guesses go to unnamed voices in order, skipping names already used', () => {
    const voices = [
      { id: 'a', name: 'Mette', named: true },
      { id: 'b', name: 'Speaker 2', named: false },
      { id: 'c', name: 'Speaker 3', named: false },
    ];
    expect(assignGuesses(voices, ['mette', 'Jonas'])).toEqual({ b: 'Jonas' });
    expect(assignGuesses(voices, ['Jonas', 'Anders', 'Bergman'])).toEqual({ b: 'Jonas', c: 'Anders' });
    expect(assignGuesses(voices, [])).toEqual({});
  });
});

describe('describeMarkers', () => {
  const lines = [
    { t: 0, text: 'Hello' },
    { t: 60, text: 'The launch moves' },
    { t: null, text: 'Untimed' },
    { t: 120, text: 'QA owner' },
  ];

  test('labels a marker with the line being said then', () => {
    expect(describeMarkers([{ t: 61 }, { t: 120 }, { t: 500 }], lines)).toEqual([
      { t: 61, text: 'The launch moves' },
      { t: 120, text: 'QA owner' },
      { t: 500, text: 'QA owner' },
    ]);
  });

  test('falls back to the first line, then to a plain label', () => {
    expect(describeMarkers([{ t: -5 }], lines)).toEqual([{ t: -5, text: 'Hello' }]);
    expect(describeMarkers([{ t: 5 }], [])).toEqual([{ t: 5, text: 'Marked moment' }]);
  });
});

describe('whereItLives', () => {
  const keepAll = { audio: 'keep', text: 'keep', deleteAudioAfterOutcome: false } as const;
  const base = { retention: keepAll, audioBytes: null, hasAudio: true, tag: null, ruleDestination: null, onPhone: false };

  test('keeps everything until told otherwise', () => {
    expect(whereItLives(base)).toBe(
      'The recording is kept here. Nothing is sent until you click Send; the recording never goes.',
    );
    expect(whereItLives({ ...base, audioBytes: 180 * 1024 * 1024, onPhone: true })).toBe(
      'The recording is kept here — 180 MB. Nothing is sent until you tap Send; the recording never goes.',
    );
  });

  test('follows the retention schedule', () => {
    expect(whereItLives({ ...base, retention: { ...keepAll, audio: '30d' } })).toContain(
      'The recording is dropped 30 days after it was made.',
    );
    expect(whereItLives({ ...base, retention: { ...keepAll, deleteAudioAfterOutcome: true, audio: '7d' } })).toContain(
      'The recording is dropped once the outcome is written.',
    );
    expect(whereItLives({ ...base, retention: { ...keepAll, text: '90d' } })).toContain(
      'The text is deleted 90 days after it was made.',
    );
  });

  test('says when the recording is already gone', () => {
    expect(whereItLives({ ...base, hasAudio: false })).toStartWith('The recording has been dropped; the text is kept.');
  });

  test('names the tag rule that sends on its own', () => {
    expect(whereItLives({ ...base, tag: 'Roadmap', ruleDestination: 'Maskin' })).toBe(
      'The recording is kept here. Roadmap sends the outcome to Maskin on its own; the recording never goes.',
    );
    expect(whereItLives({ ...base, tag: 'Roadmap' })).toContain('Nothing is sent until you click Send');
  });

  test('still reads before the retention setting is known', () => {
    expect(whereItLives({ ...base, retention: null })).toStartWith('The recording is kept here.');
  });
});

describe('allSessionsLabel', () => {
  test('counts the sessions', () => {
    expect(allSessionsLabel(24)).toBe('All 24 sessions');
    expect(allSessionsLabel(1)).toBe('All 1 session');
  });
});
