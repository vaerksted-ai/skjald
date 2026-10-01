import { beforeEach, describe, expect, test } from 'bun:test';

import { recordingSession, whenConsentAllows } from '../../src/lib/recordingSession';

const settings = { region: 'DE', strict: true, language: 'de', source: 'user' as const };

beforeEach(() => {
  recordingSession.reset();
  recordingSession.setJournal(null);
});

describe('a take', () => {
  test('begins with the announcement pending and nobody on the list', () => {
    recordingSession.begin();
    const s = recordingSession.get();
    expect(s.consentPending).toBe(true);
    expect(s.participants).toEqual([]);
  });

  test('keeps where you record from one take to the next', () => {
    recordingSession.setConsentSettings(settings);
    recordingSession.begin();
    expect(recordingSession.get().consentSettings).toEqual(settings);
    recordingSession.reset();
    expect(recordingSession.get().consentSettings).toEqual(settings);
  });

  test('the calendar event the start was for survives begin and is gone after the take', () => {
    recordingSession.setCalendarEvent({ id: 'ek-1', source: 'apple' }, ['Mette', 'Jonas']);
    recordingSession.begin();
    expect(recordingSession.get().calendarEvent).toEqual({ id: 'ek-1', source: 'apple' });
    // Seeded from the event's attendees, as the consent screen does.
    recordingSession.seedParticipants(recordingSession.get().calendarAttendees);
    expect(recordingSession.get().participants.map((p) => p.name)).toEqual(['Mette', 'Jonas']);
    recordingSession.reset();
    expect(recordingSession.get().calendarEvent).toBeNull();
    expect(recordingSession.get().calendarAttendees).toEqual([]);
  });

  test('a take that was not for an event has none', () => {
    recordingSession.begin();
    expect(recordingSession.get().calendarEvent).toBeNull();
  });

  test('hand-added participants survive a calendar seed; ticking works', () => {
    recordingSession.begin();
    recordingSession.addParticipant('Anders');
    recordingSession.seedParticipants(['Mette']);
    recordingSession.toggleParticipant('Anders');
    expect(recordingSession.get().participants).toEqual([{ name: 'Anders', agreed: true }]);
    recordingSession.removeParticipant('anders');
    expect(recordingSession.get().participants).toEqual([]);
  });

  test('confirming closes the card and leaves the consent record for the extras', () => {
    recordingSession.begin();
    recordingSession.addParticipant('Mette');
    recordingSession.confirmConsent({
      announcedAt: '2026-09-30T10:00:00.000Z',
      region: 'DE',
      language: 'de',
      wording: 'x',
      strict: true,
      participants: [{ name: 'Mette', agreed: true }],
    });
    const s = recordingSession.get();
    expect(s.consentPending).toBe(false);
    expect(s.participants).toEqual([]);
    expect(recordingSession.toExtras()?.consent?.participants).toEqual([{ name: 'Mette', agreed: true }]);
  });

  test('skipping the announcement (the toggle is off) keeps the take and writes no consent record', () => {
    recordingSession.begin();
    recordingSession.mark(3);
    recordingSession.skipConsent();
    const s = recordingSession.get();
    expect(s.consentPending).toBe(false);
    expect(s.consent).toBeNull();
    expect(recordingSession.toExtras()?.consent).toBeNull();
  });

  test('changing the rules on the announcement asks everyone again', () => {
    recordingSession.begin();
    recordingSession.addParticipant('Mette');
    recordingSession.addParticipant('Jonas');
    recordingSession.toggleParticipant('Mette');
    recordingSession.clearAgreements();
    expect(recordingSession.get().participants).toEqual([
      { name: 'Mette', agreed: false },
      { name: 'Jonas', agreed: false },
    ]);
  });

  test('a low battery warning is raised, dismissed and cleared by the next take', () => {
    recordingSession.begin();
    recordingSession.batteryLow(0.08);
    expect(recordingSession.get().lowBattery).toBe(0.08);
    recordingSession.dismissBattery();
    expect(recordingSession.get().lowBattery).toBeNull();
    recordingSession.batteryLow(0.07);
    recordingSession.begin();
    expect(recordingSession.get().lowBattery).toBeNull();
  });

  test('has nothing to write when nothing was collected', () => {
    recordingSession.begin();
    expect(recordingSession.toExtras()).toBeNull();
  });
});

describe('the crash-safe journal', () => {
  test('a marker and a note go to the journal the moment they are made', () => {
    const seen: string[] = [];
    recordingSession.setJournal({
      marker: (t) => seen.push(`marker ${t}`),
      note: (t, text) => seen.push(`note ${t} ${text}`),
    });
    recordingSession.begin();
    recordingSession.mark(12.5);
    recordingSession.addNote(30, '  price  ');
    recordingSession.addNote(31, '   ');
    expect(seen).toEqual(['marker 12.5', 'note 30 price']);
    expect(recordingSession.get().markers).toEqual([12.5]);
  });

  test('works without a journal (tests, or before the service loads)', () => {
    recordingSession.begin();
    recordingSession.mark(1);
    expect(recordingSession.get().markers).toEqual([1]);
  });
});

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('writes while a take is held for consent', () => {
  test('run at once when nothing is held', async () => {
    const ran: string[] = [];
    whenConsentAllows(() => ran.push('a'));
    await settle();
    expect(ran).toEqual(['a']);
  });

  test('wait for the announcement to be confirmed, then run in order', async () => {
    const ran: string[] = [];
    recordingSession.holdForConsent(true);
    recordingSession.begin();
    whenConsentAllows(() => ran.push('meeting'));
    whenConsentAllows(async () => {
      ran.push('line 1');
    });
    await settle();
    expect(ran).toEqual([]);
    expect(recordingSession.get().heldForConsent).toBe(true);

    recordingSession.confirmConsent({
      announcedAt: '2026-09-30T10:00:00.000Z',
      region: 'DE',
      language: 'de',
      wording: 'x',
      strict: true,
      participants: [],
    });
    expect(recordingSession.get().heldForConsent).toBe(false);
    whenConsentAllows(() => ran.push('line 2'));
    await settle();
    expect(ran).toEqual(['meeting', 'line 1', 'line 2']);
  });

  test('are never written when the take is discarded', async () => {
    const ran: string[] = [];
    recordingSession.holdForConsent(true);
    recordingSession.begin();
    whenConsentAllows(() => ran.push('meeting'));
    recordingSession.reset();
    expect(recordingSession.get().heldForConsent).toBe(false);
    await settle();
    expect(ran).toEqual([]);
  });

  test('a failing write does not stop the ones after it', async () => {
    const ran: string[] = [];
    const warn = console.warn;
    console.warn = () => {};
    whenConsentAllows(() => {
      throw new Error('disk full');
    });
    whenConsentAllows(() => ran.push('next'));
    await settle();
    console.warn = warn;
    expect(ran).toEqual(['next']);
  });
});
