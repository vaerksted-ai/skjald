import { describe, expect, test } from 'bun:test';

import {
  WRITE_UP_LINES,
  outcomeFailedNote,
  outcomeFromSummary,
  readPartialLabel,
  stopLineIndex,
  unfinishedBody,
  unfinishedTitle,
  writeUpCaption,
  writeUpLineIndex,
} from '../../src/lib/processing';

describe('outcomeFromSummary', () => {
  test('completed is written, and failed or cancelled carry their error', () => {
    expect(outcomeFromSummary({ status: 'completed' })).toEqual({ state: 'written', error: null });
    expect(outcomeFromSummary({ status: 'failed', error: 'no model' })).toEqual({ state: 'failed', error: 'no model' });
    expect(outcomeFromSummary({ status: 'cancelled' })).toEqual({ state: 'failed', error: null });
  });

  test('a completed attempt with nothing in it is reported as idle and counts as failed', () => {
    expect(outcomeFromSummary({ status: 'idle' }).state).toBe('failed');
  });

  test('anything else is still writing', () => {
    expect(outcomeFromSummary({ status: 'processing' })).toEqual({ state: 'writing', error: null });
  });
});

describe('the write-up line', () => {
  test('says the three lines of the prototype, in order', () => {
    expect([...WRITE_UP_LINES]).toEqual(['Listening back…', 'Writing it up…', 'Almost. Reading it once more.']);
  });

  test('listens back while the last of the audio is transcribed', () => {
    expect(writeUpLineIndex({ transcribing: true, elapsedSeconds: 500, estimateSeconds: 60 })).toBe(0);
  });

  test('then writes, and is almost there once 80% of the estimate has passed', () => {
    expect(writeUpLineIndex({ transcribing: false, elapsedSeconds: 0, estimateSeconds: 100 })).toBe(1);
    expect(writeUpLineIndex({ transcribing: false, elapsedSeconds: 79, estimateSeconds: 100 })).toBe(1);
    expect(writeUpLineIndex({ transcribing: false, elapsedSeconds: 80, estimateSeconds: 100 })).toBe(2);
  });

  test('without an estimate it stays on writing', () => {
    expect(writeUpLineIndex({ transcribing: false, elapsedSeconds: 900, estimateSeconds: 0 })).toBe(1);
  });

  test('the caption names the length and the device', () => {
    expect(writeUpCaption('48:12', 'phone')).toBe('48:12 · on this phone');
  });
});

describe('Unfinished', () => {
  test('the title says how far it got, in whole minutes', () => {
    expect(unfinishedTitle(31 * 60 + 40)).toBe('The write-up stopped 31 minutes in. Your recording is whole.');
    expect(unfinishedTitle(60)).toBe('The write-up stopped 1 minute in. Your recording is whole.');
  });

  test('under a minute, or unknown, it just says early', () => {
    expect(unfinishedTitle(40)).toBe('The write-up stopped early. Your recording is whole.');
    expect(unfinishedTitle(null)).toBe('The write-up stopped early. Your recording is whole.');
  });

  test('the body maps the core reason to a sentence a person can act on', () => {
    expect(unfinishedBody('Out of memory while decoding', 'phone')).toBe(
      'The phone ran low on memory. Try again when it is idle, or read what you have.',
    );
    expect(unfinishedBody('The Mac went to sleep.', 'Mac')).toBe(
      'The Mac went to sleep before it finished. Try again while it stays awake, or read what you have.',
    );
  });

  test('an unknown or missing reason never shows raw engine text', () => {
    const generic = 'The transcriber stopped before the end. Try again, or read what you have.';
    expect(unfinishedBody(null, 'iPad')).toBe(generic);
    expect(unfinishedBody('whisper_full returned -3', 'iPad')).toBe(generic);
  });

  test('the read button names the minutes it opens', () => {
    expect(readPartialLabel(31 * 60 + 5)).toBe('Read 31 min');
    expect(readPartialLabel(20)).toBe('Read what I have');
    expect(readPartialLabel(null)).toBe('Read what I have');
  });
});

describe('outcomeFailedNote', () => {
  test('keeps the recording and transcript in the message', () => {
    expect(outcomeFailedNote('boom')).toBe('The outcome could not be written: boom. The recording and the transcript are kept.');
    expect(outcomeFailedNote(null)).toBe('The outcome could not be written. The recording and the transcript are kept.');
  });
});

describe('stopLineIndex', () => {
  test('listens back while the last audio is transcribed, writes once it is being saved', () => {
    expect(WRITE_UP_LINES[stopLineIndex(false)]).toBe(WRITE_UP_LINES[0]);
    expect(WRITE_UP_LINES[stopLineIndex(true)]).toBe(WRITE_UP_LINES[1]);
  });
});
