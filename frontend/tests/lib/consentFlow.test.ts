import { describe, expect, test } from 'bun:test';

import {
  addParticipant,
  announcementRequired,
  attendeesForMoment,
  buildConsentRecord,
  confirmState,
  holdWarning,
  jurisdictionLine,
  nextRegion,
  removeParticipant,
  ruleLine,
  seedParticipants,
  toggleParticipant,
} from '../../src/lib/consentFlow';
import { consentWordingFor } from '../../src/lib/consentWording';
import type { ConsentParticipant } from '../../src/lib/recordingSession';

const people = (...names: string[]): ConsentParticipant[] => names.map((name) => ({ name, agreed: false }));

describe('participants', () => {
  test('adding trims, collapses spaces and starts unticked', () => {
    expect(addParticipant([], '  Mette   Jensen ')).toEqual([{ name: 'Mette Jensen', agreed: false }]);
  });

  test('blank names change nothing', () => {
    const list = people('Mette');
    expect(addParticipant(list, '   ')).toBe(list);
  });

  test('a name already on the list, in any case, is not added twice', () => {
    const list = people('Mette');
    expect(addParticipant(list, ' mette ')).toBe(list);
  });

  test('removing and ticking match by name, ignoring case', () => {
    const list = people('Mette', 'Jonas');
    expect(removeParticipant(list, 'MEtte')).toEqual(people('Jonas'));
    expect(toggleParticipant(list, 'jonas')).toEqual([
      { name: 'Mette', agreed: false },
      { name: 'Jonas', agreed: true },
    ]);
    expect(toggleParticipant(toggleParticipant(list, 'Jonas'), 'Jonas')).toEqual(list);
  });

  test('calendar attendees seed an empty list, deduplicated, and never overwrite one', () => {
    expect(seedParticipants([], ['Mette', 'Jonas', 'mette'])).toEqual(people('Mette', 'Jonas'));
    const typed = people('Anders');
    expect(seedParticipants(typed, ['Mette'])).toBe(typed);
  });
});

describe('confirmState', () => {
  test('elsewhere it is one button, always allowed', () => {
    expect(confirmState(false, [])).toEqual({ label: 'Record', enabled: true });
    expect(confirmState(false, people('Mette'))).toEqual({ label: 'Record', enabled: true });
  });

  test('where everyone must agree it waits for someone to be added', () => {
    expect(confirmState(true, [])).toEqual({ label: 'Add who is in the room', enabled: false });
  });

  test('it counts who has agreed', () => {
    expect(confirmState(true, people('Mette', 'Jonas', 'Anders', 'Bergman'))).toEqual({ label: '0 of 4 agreed', enabled: false });
    const list = toggleParticipant(toggleParticipant(people('Mette', 'Jonas', 'Anders', 'Bergman'), 'Mette'), 'Jonas');
    expect(confirmState(true, list)).toEqual({ label: '2 of 4 agreed', enabled: false });
  });

  test('it opens once everyone is ticked, and closes again when someone new is added', () => {
    const agreed = ['Mette', 'Jonas'].reduce(toggleParticipant, people('Mette', 'Jonas'));
    expect(confirmState(true, agreed)).toEqual({ label: 'Record', enabled: true });
    expect(confirmState(true, addParticipant(agreed, 'Anders'))).toEqual({ label: '2 of 3 agreed', enabled: false });
  });
});

describe('announcementRequired', () => {
  test('follows the toggle where agreement is not asked for', () => {
    expect(announcementRequired(true, false)).toBe(true);
    expect(announcementRequired(false, false)).toBe(false);
  });

  test('stays up where everyone must agree, whatever the toggle says', () => {
    expect(announcementRequired(false, true)).toBe(true);
    expect(announcementRequired(true, true)).toBe(true);
  });
});

describe('holdWarning', () => {
  test('the strict promise is only made while the take is held', () => {
    expect(holdWarning(true, true)).toBeNull();
    expect(holdWarning(true, false)).toContain('already running');
  });

  test('elsewhere there is nothing to warn about', () => {
    expect(holdWarning(false, false)).toBeNull();
  });
});

describe('the jurisdiction line', () => {
  test('cycles Denmark, Germany, France and round again', () => {
    expect(nextRegion('DK')).toBe('DE');
    expect(nextRegion('DE')).toBe('FR');
    expect(nextRegion('FR')).toBe('DK');
  });

  test('a region outside the three starts the cycle', () => {
    expect(nextRegion('SE')).toBe('DK');
    expect(nextRegion('')).toBe('DK');
  });

  test('names the country in English', () => {
    expect(jurisdictionLine('DE')).toBe('Rules for Germany. Tap to change.');
    expect(jurisdictionLine('FR')).toBe('Rules for France. Tap to change.');
    expect(jurisdictionLine('SE')).toBe('Rules for SE. Tap to change.');
  });

  test('the rule is one line, and says everyone must agree only where they do', () => {
    expect(ruleLine('DE', true)).toBe('In Germany everyone has to agree first. Tap each person as they say yes.');
    expect(ruleLine('DK', false)).not.toContain('agree');
    expect(ruleLine('SE', true)).toContain('Everyone has to agree');
    expect(ruleLine('SE', false)).not.toContain('agree');
  });
});

describe('buildConsentRecord', () => {
  const announcedAt = '2026-09-30T10:00:00.000Z';

  test('records who agreed, in which language, where everyone had to', () => {
    const agreed = ['Mette', 'Jonas'].reduce(toggleParticipant, people('Mette', 'Jonas'));
    expect(buildConsentRecord({ announcedAt, wording: consentWordingFor('DE'), strict: true, participants: agreed })).toEqual({
      announcedAt,
      region: 'DE',
      language: 'de',
      wording: 'Ich zeichne dieses Gespräch auf. Aufnahme und Protokoll bleiben auf meinem Rechner. Ist das für alle in Ordnung?',
      strict: true,
      participants: [
        { name: 'Mette', agreed: true },
        { name: 'Jonas', agreed: true },
      ],
    });
  });

  test('a Cloud meeting records the English Cloud line that was shown, in English', () => {
    const record = buildConsentRecord({
      announcedAt,
      wording: consentWordingFor('DK', 'audio'),
      strict: false,
      participants: [],
    });
    expect(record.wording).toBe(consentWordingFor('DK', 'audio').cloudLine ?? '');
    expect(record.language).toBe('en');
    expect(record.region).toBe('DK');
  });

  test('a Cloud meeting where everyone must agree still records who agreed', () => {
    const agreed = ['Mette'].reduce(toggleParticipant, people('Mette'));
    const record = buildConsentRecord({
      announcedAt,
      wording: consentWordingFor('DE', 'audio'),
      strict: true,
      participants: agreed,
    });
    expect(record.strict).toBe(true);
    expect(record.participants).toEqual([{ name: 'Mette', agreed: true }]);
  });

  test('elsewhere it keeps no participants', () => {
    const record = buildConsentRecord({
      announcedAt,
      wording: consentWordingFor('DK'),
      strict: false,
      participants: people('Mette'),
    });
    expect(record.strict).toBe(false);
    expect(record.participants).toEqual([]);
    expect(record.language).toBe('da');
  });
});

describe('attendeesForMoment', () => {
  const now = new Date('2026-09-30T10:00:00Z');
  const event = (start: string, end: string, ...attendees: string[]) => ({ start, end, attendees });

  test('takes the invite of the meeting that is on now', () => {
    const events = [
      event('2026-09-30T09:30:00Z', '2026-09-30T10:30:00Z', 'Mette', 'Jonas'),
      event('2026-09-30T11:00:00Z', '2026-09-30T12:00:00Z', 'Anders'),
    ];
    expect(attendeesForMoment(events, now)).toEqual(['Mette', 'Jonas']);
  });

  test('when meetings overlap, the one that started last', () => {
    const events = [
      event('2026-09-30T09:00:00Z', '2026-09-30T11:00:00Z', 'Old'),
      event('2026-09-30T09:55:00Z', '2026-09-30T10:30:00Z', 'New'),
    ];
    expect(attendeesForMoment(events, now)).toEqual(['New']);
  });

  test('otherwise the next one starting within half an hour', () => {
    const events = [
      event('2026-09-30T11:00:00Z', '2026-09-30T12:00:00Z', 'Later'),
      event('2026-09-30T10:20:00Z', '2026-09-30T11:00:00Z', 'Soon'),
    ];
    expect(attendeesForMoment(events, now)).toEqual(['Soon']);
  });

  test('nothing when no meeting is near, or the times cannot be read', () => {
    expect(attendeesForMoment([event('2026-09-30T13:00:00Z', '2026-09-30T14:00:00Z', 'Far')], now)).toEqual([]);
    expect(attendeesForMoment([event('soon', 'later', 'Bad')], now)).toEqual([]);
    expect(attendeesForMoment([], now)).toEqual([]);
  });
});
