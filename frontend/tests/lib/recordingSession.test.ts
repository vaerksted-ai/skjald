import { beforeEach, describe, expect, test } from 'bun:test';

import { recordingSession, whenConsentAllows } from '../../src/lib/recordingSession';

const settings = { region: 'DE', strict: true, language: 'de', source: 'user' as const };

beforeEach(() => recordingSession.reset());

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
