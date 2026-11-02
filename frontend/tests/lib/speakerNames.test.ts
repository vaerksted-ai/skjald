import { describe, expect, it } from 'bun:test';
import {
  inviteNames,
  ME_SPEAKER_ID,
  MAX_NAME_SUGGESTIONS,
  nameSuggestions,
  singleGuest,
  unplacedInvitees,
  whichVoice,
  speakerGuessPrompt,
} from '../../src/components/session/speakerNames';

const voice = (id: string, name: string, named: boolean) => ({ id, name, named });

describe('inviteNames', () => {
  it('trims, drops blanks and repeats, keeps the invite order', () => {
    expect(inviteNames([' Mette ', '', 'mette', 'Jonas', '   '])).toEqual(['Mette', 'Jonas']);
    expect(inviteNames(null)).toEqual([]);
    expect(inviteNames(undefined)).toEqual([]);
  });

  it('never offers "You" or the recording person, or a scrubbed entry', () => {
    expect(inviteNames(['You', 'me', 'Me', 'Mette', 'Anna [removed]'])).toEqual(['Mette']);
  });
});

describe('nameSuggestions', () => {
  const voices = [voice('a', 'Speaker 1', false), voice('b', 'Jonas', true), voice('c', 'Speaker 3', false)];

  it('puts names no other speaker has first, then the ones already taken', () => {
    expect(nameSuggestions(['Jonas', 'Mette', 'Karin'], voices, 'a')).toEqual(['Mette', 'Karin', 'Jonas']);
  });

  it('counts the voice being renamed as free for its own name', () => {
    expect(nameSuggestions(['Jonas', 'Mette'], voices, 'b')).toEqual(['Jonas', 'Mette']);
  });

  it('matches names ignoring case and offers nothing without attendees', () => {
    expect(nameSuggestions(['jonas', 'Mette'], voices, 'a')).toEqual(['Mette', 'jonas']);
    expect(nameSuggestions([], voices, 'a')).toEqual([]);
    expect(nameSuggestions(undefined, voices, 'a')).toEqual([]);
  });

  it('is capped', () => {
    const many = Array.from({ length: 20 }, (_, i) => `Person ${i}`);
    expect(nameSuggestions(many, voices, 'a')).toHaveLength(MAX_NAME_SUGGESTIONS);
  });

  it('does not treat a placeholder name as used', () => {
    expect(nameSuggestions(['Speaker 3'], voices, 'a')).toEqual(['Speaker 3']);
  });
});

describe('singleGuest (the auto-suggestion)', () => {
  const two = [
    { id: ME_SPEAKER_ID, name: 'Me' },
    { id: 'a', name: 'Speaker 1' },
  ];
  const voices = [voice('a', 'Speaker 1', false)];

  it('asks about the other voice when it is two speakers and one other attendee', () => {
    expect(singleGuest(two, voices, ['Mette Hansen'])).toEqual({ voiceId: 'a', name: 'Mette Hansen' });
  });

  it('ignores the person themself in the invite', () => {
    expect(singleGuest(two, voices, ['You', 'Mette'])).toEqual({ voiceId: 'a', name: 'Mette' });
  });

  it('does not ask with two or more other attendees, or none', () => {
    expect(singleGuest(two, voices, ['Mette', 'Jonas'])).toBeNull();
    expect(singleGuest(two, voices, [])).toBeNull();
    expect(singleGuest(two, voices, null)).toBeNull();
  });

  it('does not ask unless exactly two speakers, one of them the person recording', () => {
    expect(singleGuest([{ id: 'a', name: 'Speaker 1' }], voices, ['Mette'])).toBeNull();
    const three = [...two, { id: 'b', name: 'Speaker 2' }];
    expect(singleGuest(three, [...voices, voice('b', 'Speaker 2', false)], ['Mette'])).toBeNull();
    const noMe = [
      { id: 'a', name: 'Speaker 1' },
      { id: 'b', name: 'Speaker 2' },
    ];
    expect(singleGuest(noMe, [...voices, voice('b', 'Speaker 2', false)], ['Mette'])).toBeNull();
  });

  it('does not ask when the other voice already has a name', () => {
    expect(singleGuest([two[0], { id: 'a', name: 'Karin' }], [voice('a', 'Karin', true)], ['Mette'])).toBeNull();
  });

  it('does not ask when the name is already on a speaker here', () => {
    expect(singleGuest([two[0], { id: 'a', name: 'Speaker 1' }], voices, ['Me'])).toBeNull();
    expect(singleGuest([{ id: ME_SPEAKER_ID, name: 'Mette' }, two[1]], voices, ['Mette'])).toBeNull();
  });
});

describe('speakerGuessPrompt', () => {
  it('asks a question and says it cannot tell from the voice', () => {
    const { question, reason } = speakerGuessPrompt({ voiceId: 'a', name: 'Mette' });
    expect(question).toBe('Is this Mette?');
    expect(reason).toContain('cannot tell from the voice');
    expect(question + reason).not.toContain('!');
  });
});

describe('unplacedInvitees', () => {
  it('keeps an invitee no voice carries and drops one that is placed', () => {
    const vs = [voice('a', 'Speaker 1', false), voice('b', 'Hanna Zoon', true)];
    expect(unplacedInvitees(vs, ['Hanna Zoon', 'Mette'])).toEqual(['Mette']);
    expect(unplacedInvitees([voice('a', 'Speaker 1', false)], ['Hanna Zoon'])).toEqual(['Hanna Zoon']);
  });
});

describe('whichVoice (two voices, no me track)', () => {
  const two = [voice('a', 'Speaker 1', false), voice('b', 'Speaker 2', false)];
  it('asks when there are two unnamed voices and one invitee', () => {
    expect(whichVoice(two, ['Hanna Zoon'])).toEqual({ name: 'Hanna Zoon', voices: two });
  });
  it('does not ask with a me voice, other counts, a named voice or no single invitee', () => {
    expect(whichVoice([voice(ME_SPEAKER_ID, 'Me', true), voice('a', 'Speaker 1', false)], ['Hanna'])).toBeNull();
    expect(whichVoice([...two, voice('c', 'Speaker 3', false)], ['Hanna'])).toBeNull();
    expect(whichVoice([voice('a', 'Karin', true), voice('b', 'Speaker 2', false)], ['Hanna'])).toBeNull();
    expect(whichVoice(two, ['Hanna', 'Jonas'])).toBeNull();
    expect(whichVoice(two, [])).toBeNull();
  });
});
