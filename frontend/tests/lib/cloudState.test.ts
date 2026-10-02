import { describe, expect, test } from 'bun:test';

import {
  type CloudErrorKind,
  classifyCloudError,
  cloudConnectionLine,
  cloudDevLine,
  cloudFailureCopy,
  formatAudioTime,
  trialLine,
  uploadProgress,
  usageFraction,
  usageNote,
  usageValue,
} from '../../src/lib/cloudState';

const usage = { audioSeconds: 12600, limitSeconds: 36000, periodStart: '2026-10-01T00:00:00Z', periodEnd: '2026-11-01T12:00:00Z' };

describe('classifyCloudError', () => {
  test.each<[string, CloudErrorKind]>([
    ['Cloud quota exhausted for this period', 'quota'],
    ['You have used all your hours', 'quota'],
    ['No active plan. Start Skjald Cloud.', 'no_plan'],
    ['subscription expired', 'no_plan'],
    ['Rate limited, slow down', 'rate_limited'],
    ['HTTP 429', 'rate_limited'],
    ['The service is busy (at capacity)', 'capacity'],
    ['503 Service Unavailable', 'capacity'],
    ['You appear to be offline', 'offline'],
    ['could not reach the cloud: connection refused', 'offline'],
    ['something odd', 'other'],
    ['', 'other'],
  ])('%s -> %s', (message, kind) => {
    expect(classifyCloudError(message)).toBe(kind);
  });
  test('null and undefined are other', () => {
    expect(classifyCloudError(null)).toBe('other');
    expect(classifyCloudError(undefined)).toBe('other');
  });
});

describe('usage wording', () => {
  test('audio time', () => {
    expect(formatAudioTime(0)).toBe('0 min');
    expect(formatAudioTime(2520)).toBe('42 min');
    expect(formatAudioTime(12600)).toBe('3.5 h');
    expect(formatAudioTime(36000)).toBe('10 h');
  });
  test('value, fraction and note', () => {
    expect(usageValue(usage)).toBe('3.5 h of 10 h');
    expect(usageFraction(usage)).toBeCloseTo(0.35);
    expect(usageFraction(null)).toBe(0);
    expect(usageFraction({ ...usage, limitSeconds: 0 })).toBe(0);
    expect(usageFraction({ ...usage, audioSeconds: 99999 })).toBe(1);
    expect(usageNote(usage)).toMatch(/^6\.5 h left\. Resets on \d+ (October|November)\.$/);
    expect(usageNote({ ...usage, audioSeconds: 36000 })).toMatch(/^All hours used\./);
  });
  test('trial line', () => {
    expect(trialLine(null)).toBeNull();
    expect(trialLine(0)).toBeNull();
    expect(trialLine(600)).toBe('10 min of free cloud time left');
  });
  test('connection line', () => {
    expect(cloudConnectionLine(null)).toBe('Not connected');
    const base = { connected: true, stale: false, plan: 'cloud' as const, usage, trialSecondsLeft: null };
    expect(cloudConnectionLine(base)).toBe('Skjald Cloud is on');
    expect(cloudConnectionLine({ ...base, plan: 'none' })).toBe('Connected, no plan');
    expect(cloudConnectionLine({ ...base, stale: true })).toMatch(/out of date/);
  });
});

describe('upload progress', () => {
  test('fraction, or null when unknown', () => {
    expect(uploadProgress(50, 200)).toBe(0.25);
    expect(uploadProgress(null, 200)).toBeNull();
    expect(uploadProgress(10, 0)).toBeNull();
    expect(uploadProgress(300, 200)).toBe(1);
  });
});

describe('cloudFailureCopy', () => {
  test('each class has the right action', () => {
    expect(cloudFailureCopy('no_plan').primary?.action).toBe('buy');
    expect(cloudFailureCopy('quota', '1 November').body).toContain('1 November');
    expect(cloudFailureCopy('quota').primary?.action).toBe('wait');
    for (const k of ['capacity', 'rate_limited', 'offline', 'other'] as const) {
      expect(cloudFailureCopy(k).primary?.action).toBe('retry');
      expect(cloudFailureCopy(k).body).toContain('recording is kept');
    }
  });
});

import { cloudStageFor, cloudStageText } from '../../src/lib/cloudState';

describe('cloudStageFor', () => {
  const base = { uploadFraction: null, transcribedUntil: null, audioDuration: 600, sawTranscript: false };
  test('stages in order', () => {
    expect(cloudStageFor(base)).toBe('uploading');
    expect(cloudStageFor({ ...base, uploadFraction: 0.4 })).toBe('uploading');
    expect(cloudStageFor({ ...base, uploadFraction: 1 })).toBe('transcribing');
    expect(cloudStageFor({ ...base, transcribedUntil: 120 })).toBe('transcribing');
    expect(cloudStageFor({ ...base, transcribedUntil: 600 })).toBe('writing');
  });
  test('text carries the percentage only while uploading', () => {
    expect(cloudStageText('uploading', null)).toBe('Sending the recording…');
    expect(cloudStageText('uploading', 0.424)).toBe('Sending the recording 42%');
    expect(cloudStageText('writing', 0.5)).toBe('Writing it up…');
  });
});

// The sentences the Rust core really produces (CloudError's Display, cloud_processing.rs).
// If one of these changes there, this test must change with it.
describe('classifyCloudError against the real Rust messages', () => {
  const cases: Array<[string, CloudErrorKind]> = [
    ['Skjald Cloud needs a plan. Your free trial hours are used up.', 'no_plan'],
    ["Your cloud plan's hours for this month are used up. The recording stays on this device.", 'quota'],
    ['Skjald Cloud is full for today. Try again tomorrow, or process this one on the device.', 'capacity'],
    ['Skjald Cloud asked us to wait. Try again in 30 seconds.', 'rate_limited'],
    ['Could not reach Skjald Cloud: error sending request for url (https://x/v1/jobs)', 'offline'],
  ];
  for (const [message, kind] of cases) {
    test(`${kind}: ${message.slice(0, 40)}`, () => expect(classifyCloudError(message)).toBe(kind));
  }
});

describe('cloudDevLine', () => {
  const base = { connected: true, stale: false, plan: 'cloud' as const, usage: null, trialSecondsLeft: null };
  test('says what it is connected to and as what', () => {
    expect(cloudDevLine({ ...base, tokenKind: 'static', serviceUrl: 'http://localhost:8787' })).toBe('beta key, plan cloud at localhost:8787');
    expect(
      cloudDevLine({ ...base, plan: 'none', tokenKind: 'install', installId: '0123456789abcdef', serviceUrl: 'https://cloud.example.com' }),
    ).toBe('install, 01234567, plan none at cloud.example.com');
  });
  test('says when it is offline or not connected, with the reason', () => {
    expect(cloudDevLine({ ...base, stale: true, tokenKind: 'install' })).toBe('Offline, last known: install, plan cloud');
    expect(cloudDevLine({ ...base, connected: false, error: 'Skjald Cloud is not signed in.' })).toBe('Not connected: Skjald Cloud is not signed in.');
    expect(cloudDevLine({ ...base, connected: false })).toBe('Not connected');
    expect(cloudDevLine(null)).toBe('Not read yet');
  });
});
