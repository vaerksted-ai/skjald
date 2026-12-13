import { describe, expect, it } from 'bun:test';
import {
  inviteNames,
  ME_SPEAKER_ID,
  MAX_NAME_SUGGESTIONS,
  nameSuggestions,
  singleGuest,
  buildPeople,
  filterPeople,
  planPick,
  unplacedInvitees,
  whichVoice,
  whichVoiceOf,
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

describe('whichVoiceOf (three or more speakers)', () => {
  const me = voice(ME_SPEAKER_ID, 'Me', true);
  const open = [voice('a', 'Speaker 1', false), voice('b', 'Speaker 2', false)];

  it('asks about the first invitee no voice carries, with every unnamed voice to pick from', () => {
    expect(whichVoiceOf([me, ...open], ['Hanna', 'Jonas'])).toEqual({ name: 'Hanna', voices: open });
  });
  it('moves on to the next invitee after a name is placed or answered Not now', () => {
    const placed = [me, voice('a', 'Hanna', true), voice('b', 'Speaker 2', false)];
    expect(whichVoiceOf(placed, ['Hanna', 'Jonas'])).toEqual({ name: 'Jonas', voices: [placed[2]] });
    expect(whichVoiceOf([me, ...open], ['Hanna', 'Jonas'], ['hanna'])?.name).toBe('Jonas');
  });
  it('never offers the recording person as a voice to pick, or a named voice', () => {
    expect(whichVoiceOf([me, voice('a', 'Karin', true), voice('b', 'Speaker 2', false)], ['Hanna'])?.voices.map((v) => v.id)).toEqual(['b']);
  });
  it('asks nothing without an unplaced invitee, an unnamed voice, or with a crowd of voices', () => {
    expect(whichVoiceOf([me, ...open], [])).toBeNull();
    expect(whichVoiceOf([me, voice('a', 'Hanna', true)], ['Hanna'])).toBeNull();
    expect(whichVoiceOf([me, ...open], ['Hanna'], ['Hanna'])).toBeNull();
    const crowd = Array.from({ length: 6 }, (_, i) => voice(`v${i}`, `Speaker ${i + 1}`, false));
    expect(whichVoiceOf(crowd, ['Hanna'])).toBeNull();
  });
});

describe('buildPeople (the picker list)', () => {
  const v = (id: string, name: string, named = true, sessions = 1) => ({ id, name, named, sessions });
  const base = { currentId: 'cur', attendees: [] as string[], myName: null as string | null };

  it('lists you first, then this meeting, the invite, then saved people, each name once', () => {
    const people = buildPeople({
      ...base,
      myName: 'Sebastian',
      attendees: ['Hanna Zoon', 'Jonas'],
      meetingVoices: [v('cur', 'Speaker 1', false), v('m2', 'Speaker 2', false)],
      savedVoices: [v('s1', 'Lars', true, 3), v('s2', 'Hanna Zoon', true, 2), v('cur', 'Speaker 1', false)],
    });
    expect(people.map((p) => [p.kind, p.name])).toEqual([
      ['me', 'Sebastian'],
      ['meeting', 'Speaker 2'],
      ['invite', 'Hanna Zoon'],
      ['invite', 'Jonas'],
      ['saved', 'Lars'],
    ]);
    expect(people.find((p) => p.name === 'Hanna Zoon')?.speakerId).toBe('s2'); // the stored voice, not a new one
    expect(people.find((p) => p.name === 'Jonas')?.speakerId).toBeNull();
    expect(people.find((p) => p.name === 'Lars')?.detail).toBe('3 meetings');
  });

  it('finds your stored voice by your name, and offers "Me" to add a name when there is none', () => {
    const withName = buildPeople({ ...base, myName: 'Sebastian', meetingVoices: [], savedVoices: [v('me1', 'Sebastian')] });
    expect(withName[0]).toMatchObject({ kind: 'me', speakerId: 'me1' });
    const without = buildPeople({ ...base, meetingVoices: [], savedVoices: [] });
    expect(without[0]).toMatchObject({ kind: 'me', name: 'Me', speakerId: null, detail: 'Add your name' });
  });

  it('offers the computer account name as "me" until the person gives one', () => {
    const people = buildPeople({ ...base, suggestedMyName: 'Sebastian Krumhausen', meetingVoices: [], savedVoices: [] });
    expect(people[0]).toMatchObject({ kind: 'me', name: 'Sebastian Krumhausen', detail: 'From this Mac' });
    const given = buildPeople({ ...base, myName: 'Sebastian', suggestedMyName: 'Sebastian Krumhausen', meetingVoices: [], savedVoices: [] });
    expect(given[0]).toMatchObject({ name: 'Sebastian', detail: 'You' });
  });

  it('leaves out the voice being edited and its own name, and the placeholders among the saved', () => {
    const people = buildPeople({
      ...base,
      currentId: 'h',
      meetingVoices: [v('h', 'Hanna Zoon')],
      savedVoices: [v('h', 'Hanna Zoon'), v('x', 'Speaker 7', false), v('y', 'Speaker 8', true)],
      attendees: ['Hanna Zoon'],
      myName: 'Sebastian',
    });
    expect(people.map((p) => p.name)).toEqual(['Sebastian']);
  });
});

describe('filterPeople', () => {
  it('keeps names that contain what was typed', () => {
    const ps = [
      { name: 'Hanna Zoon', speakerId: 'a', kind: 'saved' as const, detail: '' },
      { name: 'Lars', speakerId: 'b', kind: 'saved' as const, detail: '' },
    ];
    expect(filterPeople(ps, 'han').map((p) => p.name)).toEqual(['Hanna Zoon']);
    expect(filterPeople(ps, '  ')).toHaveLength(2);
  });
});

describe('planPick', () => {
  it('assigns to a saved person, merges into an unnamed voice, names when nobody is stored', () => {
    expect(planPick({ name: 'Lars', speakerId: 's' }, { voiceId: 'v', everyLine: true })).toEqual({ type: 'assign', knownId: 's' });
    expect(planPick({ name: 'Speaker 2', speakerId: 'm' }, { voiceId: 'v', everyLine: true })).toEqual({ type: 'merge', name: 'Speaker 2' });
    expect(planPick({ name: 'Jonas', speakerId: null }, { voiceId: 'v', everyLine: true })).toEqual({ type: 'name', name: 'Jonas' });
  });
  it('moves only the line when asked, and does nothing for the same voice', () => {
    expect(planPick({ name: 'Lars', speakerId: 's' }, { voiceId: 'v', everyLine: false })).toEqual({ type: 'line', speakerId: 's' });
    expect(planPick({ name: 'Jonas', speakerId: null }, { voiceId: 'v', everyLine: false })).toEqual({ type: 'lineNamed', name: 'Jonas' });
    expect(planPick({ name: 'Lars', speakerId: 'v' }, { voiceId: 'v', everyLine: true })).toBeNull();
  });
});
