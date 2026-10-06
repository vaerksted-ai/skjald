import { describe, expect, test } from 'bun:test';

import {
  applyChoice,
  confidenceLabel,
  isFlagged,
  lineAction,
  lineLabel,
  lineMarker,
  planAssign,
  planCorrection,
  uncertainNote,
  type EditResult,
} from '../../src/components/session/lineCorrection';

const line = { speakerName: 'Mette', edited: false, lowConfidence: false };

describe('row markers', () => {
  test('an uncorrected uncertain line says so and asks to be checked', () => {
    const uncertain = { ...line, lowConfidence: true };
    expect(lineMarker(uncertain)).toBe('low confidence');
    expect(lineLabel(uncertain)).toBe('Mette · low confidence');
    expect(lineAction(uncertain)).toBe('Check');
    expect(isFlagged(uncertain)).toBe(true);
  });

  test('a corrected line is "edited" and no longer flagged, even if the flag is still set', () => {
    const corrected = { ...line, edited: true, lowConfidence: true };
    expect(lineLabel(corrected)).toBe('Mette · edited');
    expect(lineAction(corrected)).toBe('Edit');
    expect(isFlagged(corrected)).toBe(false);
  });

  test('a plain line, or one with no score, shows nothing extra', () => {
    expect(lineMarker(line)).toBeNull();
    expect(lineLabel(line)).toBe('Mette');
    expect(lineAction(line)).toBe('Edit');
    expect(lineLabel({ ...line, speakerName: null })).toBe('');
  });

  test('a marker stands without a speaker name', () => {
    expect(lineLabel({ speakerName: null, edited: false, lowConfidence: true })).toBe('low confidence');
    expect(lineLabel({ speakerName: null, edited: true, lowConfidence: false })).toBe('edited');
  });
});

describe('confidenceLabel', () => {
  test('is a whole percent', () => {
    expect(confidenceLabel(0.41)).toBe('Low confidence · 41%');
    expect(confidenceLabel(0.415)).toBe('Low confidence · 42%');
    expect(confidenceLabel(0)).toBe('Low confidence · 0%');
  });

  test('stays inside 0 to 100 and drops the number when there is none', () => {
    expect(confidenceLabel(1.7)).toBe('Low confidence · 100%');
    expect(confidenceLabel(-0.2)).toBe('Low confidence · 0%');
    expect(confidenceLabel(null)).toBe('Low confidence');
    expect(confidenceLabel(Number.NaN)).toBe('Low confidence');
  });
});

describe('uncertainNote', () => {
  test('is the prototype sentence when it heard something and has options', () => {
    expect(uncertainNote({ confidence: 0.41, heard: 'Bergmann', hasOptions: true, picked: false })).toBe(
      'Low confidence · 41%. It heard “Bergmann”. Did it mean one of these?',
    );
  });

  test('leaves out what it does not know', () => {
    expect(uncertainNote({ confidence: 0.41, heard: null, hasOptions: true, picked: false })).toBe(
      'Low confidence · 41%. Did it mean one of these?',
    );
    expect(uncertainNote({ confidence: null, heard: 'Bergmann', hasOptions: false, picked: false })).toBe(
      'Low confidence. It heard “Bergmann”.',
    );
  });

  test('after a choice it only says the line is corrected, not that other lines are', () => {
    expect(uncertainNote({ confidence: 0.41, heard: 'Bergmann', hasOptions: true, picked: true })).toBe(
      'Corrected by you.',
    );
  });
});

describe('applyChoice', () => {
  const text = 'Le prix reste ouvert selon Bergmann.';

  test('puts the choice where the heard word stands', () => {
    expect(applyChoice(text, [null, 'Bergmann'], 'Bergman & Co')).toBe('Le prix reste ouvert selon Bergman & Co.');
  });

  test('a second choice replaces the first, not the original', () => {
    const first = applyChoice(text, [null, 'Bergmann'], 'Berkman');
    expect(applyChoice(first, ['Berkman', 'Bergmann'], 'Bergman & Co')).toBe(
      'Le prix reste ouvert selon Bergman & Co.',
    );
  });

  test('matches whole words only, exact case first', () => {
    expect(applyChoice('Bergmanns bergmann Bergmann', [null, 'Bergmann'], 'X')).toBe('Bergmanns bergmann X');
    expect(applyChoice('ask bergmann', [null, 'Bergmann'], 'X')).toBe('ask X');
    expect(applyChoice('Bergmanns', [null, 'Bergmann'], 'X')).toBe('Bergmanns');
  });

  test('leaves text alone when it no longer holds the word or nothing was heard', () => {
    expect(applyChoice('Something else entirely', [null, 'Bergmann'], 'X')).toBe('Something else entirely');
    expect(applyChoice(text, [null, null], 'X')).toBe(text);
  });
});

describe('planCorrection', () => {
  const speakers = [
    { id: 'a', name: 'Mette' },
    { id: 'b', name: 'Jonas' },
  ];
  const original = { text: 'Hello there', speakerId: 'a' };
  const result = (over: Partial<EditResult>): EditResult => ({
    text: 'Hello there',
    speakerId: 'a',
    everyLineFromVoice: true,
    addToVocabulary: undefined,
    ...over,
  });

  test('does nothing when nothing changed', () => {
    expect(planCorrection(original, result({ text: '  Hello there ' }), speakers)).toEqual({
      renameVoice: null,
      edit: null,
    });
    expect(planCorrection(original, result({ text: '   ' }), speakers).edit).toBeNull();
  });

  test('a text change is one overlay, trimmed, carrying the vocabulary choice', () => {
    expect(planCorrection(original, result({ text: ' Hello Bergman & Co ', addToVocabulary: true }), speakers)).toEqual({
      renameVoice: null,
      edit: { text: 'Hello Bergman & Co', speakerId: null, addToVocabulary: true },
    });
    expect(planCorrection(original, result({ text: 'Hi', addToVocabulary: false }), speakers).edit?.addToVocabulary).toBe(
      false,
    );
  });

  test('a speaker change on this line only is an overlay with no vocabulary choice', () => {
    expect(planCorrection(original, result({ speakerId: 'b', everyLineFromVoice: false, addToVocabulary: true }), speakers)).toEqual({
      renameVoice: null,
      edit: { text: null, speakerId: 'b', addToVocabulary: undefined },
    });
  });

  test('every line from this voice renames the voice, and the text stays its own overlay', () => {
    expect(planCorrection(original, result({ speakerId: 'b' }), speakers)).toEqual({
      renameVoice: { speakerId: 'a', name: 'Jonas' },
      edit: null,
    });
    expect(planCorrection(original, result({ speakerId: 'b', text: 'Hi' }), speakers)).toEqual({
      renameVoice: { speakerId: 'a', name: 'Jonas' },
      edit: { text: 'Hi', speakerId: null, addToVocabulary: undefined },
    });
  });

  test('a line with no voice of its own falls back to the per-line overlay', () => {
    expect(
      planCorrection({ text: 'Hello there', speakerId: null }, result({ speakerId: 'b' }), speakers).edit,
    ).toEqual({ text: null, speakerId: 'b', addToVocabulary: undefined });
  });
});

describe('planAssign', () => {
  const other = { id: 'b', name: 'Jonas' };
  test('every line merges the voice into the speaker by name', () => {
    expect(planAssign('a', 'l1', other, true)).toEqual({
      renameVoice: { speakerId: 'a', name: 'Jonas' },
      editLine: null,
    });
  });
  test('this line only moves just that line', () => {
    expect(planAssign('a', 'l1', other, false)).toEqual({
      renameVoice: null,
      editLine: { lineId: 'l1', speakerId: 'b' },
    });
  });
  test('giving a voice to itself does nothing', () => {
    expect(planAssign('b', 'l1', other, true)).toEqual({ renameVoice: null, editLine: null });
  });
});
