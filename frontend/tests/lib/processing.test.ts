import { describe, expect, test } from 'bun:test';

import {
  completedReason,
  failedBanner,
  failedReason,
  keptRows,
  outcomeFailedNote,
  outcomeFromSummary,
  processingNoteText,
  processingSteps,
  readPartialLabel,
  sendFromDeliveries,
  workingLabel,
  type StepsInput,
} from '../../src/lib/processing';

function input(over: Partial<StepsInput> = {}): StepsInput {
  return {
    device: 'iPad',
    languages: ['da', 'en'],
    imported: false,
    markerCount: 3,
    noteCount: 2,
    tag: 'Roadmap',
    ruleDestination: 'Maskin',
    outcome: 'writing',
    send: 'pending',
    ...over,
  };
}

const states = (over: Partial<StepsInput>) => processingSteps(input(over)).map((s) => s.state);

describe('processingSteps', () => {
  test('while the outcome is being written: done, busy, waiting', () => {
    expect(states({})).toEqual(['done', 'busy', 'wait']);
  });

  test('names the device, the languages and the counts', () => {
    const [first, second] = processingSteps(input());
    expect(first.label).toBe('Transcribed on this iPad');
    expect(first.meta).toBe('DA · EN');
    expect(second.label).toBe('Writing the outcome');
    expect(second.meta).toBe('3 markers · 2 notes');
  });

  test('counts read singular, and an import says it came from a file', () => {
    expect(processingSteps(input({ markerCount: 1, noteCount: 1 }))[1].meta).toBe('1 marker · 1 note');
    expect(processingSteps(input({ imported: true }))[1].meta).toBe('from file');
  });

  test('a tag rule: sent to the destination, automatic, and busy until it went', () => {
    expect(states({ outcome: 'written' })).toEqual(['done', 'done', 'busy']);
    expect(states({ outcome: 'written', send: 'sent' })).toEqual(['done', 'done', 'done']);
    const third = processingSteps(input({ outcome: 'written', send: 'sent' }))[2];
    expect(third.label).toBe('Sent to Maskin');
    expect(third.meta).toBe('Roadmap · automatic');
  });

  test('a failed automatic send is not reported as sent', () => {
    const third = processingSteps(input({ outcome: 'written', send: 'failed' }))[2];
    expect(third.state).toBe('failed');
    expect(third.label).toBe('Not sent to Maskin');
  });

  test('a send failing before the outcome exists changes nothing yet', () => {
    expect(states({ outcome: 'writing', send: 'failed' })).toEqual(['done', 'busy', 'wait']);
  });

  test('no rule: ready to send, waits for you', () => {
    const steps = processingSteps(input({ ruleDestination: null, tag: null, outcome: 'written' }));
    expect(steps[2]).toEqual({ label: 'Ready to send', meta: 'waits for you', state: 'done' });
    expect(states({ ruleDestination: null })).toEqual(['done', 'busy', 'wait']);
  });

  test('a failed outcome fails step two and leaves the send waiting', () => {
    expect(states({ outcome: 'failed' })).toEqual(['done', 'failed', 'wait']);
  });
});

describe('outcomeFromSummary', () => {
  test('reads the summary status as the state of this attempt', () => {
    expect(outcomeFromSummary({ status: 'completed' })).toEqual({ state: 'written', error: null });
    expect(outcomeFromSummary({ status: 'processing' })).toEqual({ state: 'writing', error: null });
    expect(outcomeFromSummary({ status: 'failed', error: 'No model' })).toEqual({ state: 'failed', error: 'No model' });
    expect(outcomeFromSummary({ status: 'cancelled' })).toEqual({ state: 'failed', error: null });
    expect(outcomeFromSummary({ status: 'idle' }).state).toBe('failed');
  });
});

describe('sendFromDeliveries', () => {
  test('one success settles it; only failures fail it; anything else is pending', () => {
    expect(sendFromDeliveries([])).toBe('pending');
    expect(sendFromDeliveries([{ status: 'pending' }])).toBe('pending');
    expect(sendFromDeliveries([{ status: 'failed' }, { status: 'success' }])).toBe('sent');
    expect(sendFromDeliveries([{ status: 'failed' }])).toBe('failed');
    expect(sendFromDeliveries([{ status: 'failed' }, { status: 'pending' }])).toBe('pending');
  });
});

describe('processingNoteText', () => {
  test('is the design sentence with the device and the estimate', () => {
    expect(processingNoteText('iPad', 60)).toBe(
      'About a minute for a meeting this length on this iPad. You can keep working; it finishes in the background and tells you when the outcome is ready.',
    );
    expect(processingNoteText('Mac', 240)).toStartWith('About 4 minutes for a meeting this length on this Mac.');
  });

  test('an import says how much audio it works through', () => {
    expect(processingNoteText('phone', 90, true, 1800)).toStartWith('About 2 minutes for 30 minutes of audio on this phone.');
  });

  test('a note on a failed outcome names the error and what is kept', () => {
    expect(outcomeFailedNote('No model')).toBe(
      'The outcome could not be written: No model. The recording and the transcript are kept.',
    );
    expect(outcomeFailedNote(null)).toBe('The outcome could not be written. The recording and the transcript are kept.');
  });
});

describe('failedBanner', () => {
  test('is the design sentence, with whole minutes and mm:ss', () => {
    expect(failedBanner(31 * 60 + 4)).toBe(
      'The transcriber stopped 31 minutes in. The recording is intact and nothing was lost — only the text after 31:04 is missing.',
    );
  });

  test('one minute is singular; under a minute says so', () => {
    expect(failedBanner(75)).toStartWith('The transcriber stopped 1 minute in.');
    expect(failedBanner(75)).toContain('after 01:15 is missing');
    expect(failedBanner(40)).toStartWith('The transcriber stopped less than a minute in.');
  });

  test('past an hour the moment carries the hour', () => {
    expect(failedBanner(3725)).toContain('62 minutes in');
    expect(failedBanner(3725)).toContain('after 1:02:05 is missing');
  });

  test('without a position it still says what is missing', () => {
    expect(failedBanner(null)).toBe(
      'The transcriber stopped before the end. The recording is intact and nothing was lost — only the text at the end is missing.',
    );
  });
});

describe('keptRows', () => {
  test('is the recording, the transcript so far, and the user\'s own notes and marks', () => {
    expect(keptRows({ audioDuration: 52 * 60, transcribedUntil: 31 * 60 + 4, lines: 84, notes: 2, marks: 1 })).toEqual([
      { label: 'The recording', meta: 'Whole · 52 min' },
      { label: 'Transcript to 31:04', meta: '84 lines' },
      { label: 'Your notes and marks', meta: '2 notes · 1 mark' },
    ]);
  });

  test('counts read singular and plural, and unknowns stay honest', () => {
    const rows = keptRows({ audioDuration: null, transcribedUntil: null, lines: 1, notes: 1, marks: 3 });
    expect(rows[0].meta).toBe('Whole');
    expect(rows[1]).toEqual({ label: 'Transcript so far', meta: '1 line' });
    expect(rows[2].meta).toBe('1 note · 3 marks');
  });
});

describe('failedReason', () => {
  test('is the reported reason, then what Skjald did', () => {
    expect(failedReason('The iPad ran out of memory while another app was recording video.')).toBe(
      'The iPad ran out of memory while another app was recording video. Skjald kept what it had rather than throwing the session away.',
    );
  });

  test('gives a reason without a full stop one', () => {
    expect(failedReason('Out of memory')).toStartWith('Out of memory. Skjald kept');
  });

  test('has a plain fallback for an unknown reason', () => {
    expect(failedReason(null)).toBe(
      'The transcriber stopped before it reached the end. Skjald kept what it had rather than throwing the session away.',
    );
    expect(failedReason('  ')).toStartWith('The transcriber stopped before it reached the end.');
  });

  test('once the rest is in it says so, and whether the outcome was rewritten', () => {
    expect(completedReason(52 * 60, true)).toBe('The full 52 minutes are transcribed and the outcome has been rewritten.');
    expect(completedReason(52 * 60, false)).toBe('The full 52 minutes are transcribed.');
    expect(completedReason(null, false)).toBe('The full recording is transcribed.');
  });
});

describe('button labels', () => {
  test('read the minutes I have', () => {
    expect(readPartialLabel(31 * 60 + 4)).toBe('Read the 31 minutes I have');
    expect(readPartialLabel(61)).toBe('Read the 1 minute I have');
    expect(readPartialLabel(20)).toBe('Read what I have');
    expect(readPartialLabel(null)).toBe('Read what I have');
  });

  test('working through what is left', () => {
    expect(workingLabel(31 * 60 + 4, 52 * 60)).toBe('Working through 21 minutes');
    expect(workingLabel(51 * 60 + 40, 52 * 60)).toBe('Working through 1 minute');
    expect(workingLabel(null, 52 * 60)).toBe('Transcribing the rest');
  });
});
