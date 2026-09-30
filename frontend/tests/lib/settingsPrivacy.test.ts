import { describe, expect, test } from 'bun:test';

import {
  ERASE_NO_MATCH,
  applyLabel,
  auditSentence,
  auditTime,
  canApplyErasure,
  erasureConfirmCopy,
  erasureCounts,
  erasureModes,
  heldSentence,
  outcomeModelLabel,
  processingRecordRows,
  progressFraction,
  receiptSentence,
  receiptSkippedLine,
  searchResultLine,
  storageSentence,
  transcriptionLabel,
  usesCloudWords,
} from '../../src/components/settings/privacy';
import type {
  AuditEvent,
  ErasureMatch,
  ErasureReceipt,
  ErasureSearch,
  ProcessingRecord,
} from '../../src/services/privacyService';
import { FREE_PLAN, type PlanState } from '../../src/services/planState';

function match(id: string, lines: number, held = false): ErasureMatch {
  return { meetingId: id, title: id, startedAt: '2026-07-24T10:00:00Z', lineCount: lines, mentionCount: 0, held };
}

function search(matches: ErasureMatch[], voicePrints = 1, otherMentions = 0): ErasureSearch {
  return {
    query: 'Bergman',
    matches,
    totalLines: matches.reduce((n, m) => n + m.lineCount, 0),
    voicePrints,
    otherMentions,
  };
}

// 6 sessions, one on hold: 41 lines in all, 36 of them outside the hold.
const SIX = search([
  match('a', 10),
  match('b', 8),
  match('c', 7),
  match('d', 6),
  match('e', 5),
  match('held', 5, true),
]);

function receipt(over: Partial<ErasureReceipt>): ErasureReceipt {
  return {
    id: 'erasure-1',
    appliedAt: '2026-08-01T12:00:00Z',
    mode: 'replace',
    sessionsActed: 5,
    linesRemoved: 0,
    mentionsReplaced: 0,
    outcomesQueued: 0,
    outcomesBlanked: 0,
    voicePrintsDeleted: 1,
    otherRecordsScrubbed: 0,
    skippedHeld: [],
    complete: true,
    ...over,
  };
}

describe('the search result line', () => {
  test('is built from the response, in the design order', () => {
    expect(searchResultLine(SIX)).toBe('Bergman · 6 sessions · 41 lines · 1 voice print');
  });

  test('singular and plural', () => {
    expect(searchResultLine(search([match('a', 1)], 2))).toBe('Bergman · 1 session · 1 line · 2 voice prints');
  });

  test('says no one appears when nothing was found', () => {
    expect(searchResultLine(search([], 0))).toBe(ERASE_NO_MATCH);
  });

  test('a voice print with no session is still a finding', () => {
    expect(searchResultLine(search([], 1))).toBe('Bergman · no sessions · 0 lines · 1 voice print');
  });

  test('mentions outside sessions are counted when there are any', () => {
    expect(searchResultLine(search([match('a', 2)], 0, 3))).toBe(
      'Bergman · 1 session · 2 lines · 0 voice prints · 3 other records',
    );
    expect(searchResultLine(search([], 0, 1))).toBe('Bergman · no sessions · 0 lines · 0 voice prints · 1 other record');
  });
});

describe('what an erasure acts on', () => {
  test('leaves the sessions on hold out of the counts', () => {
    expect(erasureCounts(SIX)).toEqual({ matched: 6, sessions: 5, lines: 36, held: 1, voicePrints: 1, otherRecords: 0 });
  });

  test('is all zero before a search', () => {
    expect(erasureCounts(null)).toEqual({ matched: 0, sessions: 0, lines: 0, held: 0, voicePrints: 0, otherRecords: 0 });
  });

  test('the button says what will happen, with the real numbers', () => {
    const counts = erasureCounts(SIX);
    expect(applyLabel('replace', counts)).toBe('Replace the name');
    expect(applyLabel('removeLines', counts)).toBe('Remove 36 lines');
    expect(applyLabel('deleteSessions', counts)).toBe('Delete 5 sessions');
    expect(applyLabel('deleteSessions', erasureCounts(search([match('a', 1)])))).toBe('Delete 1 session');
  });

  test('needs a session, a voice print or another record to act on', () => {
    expect(canApplyErasure(erasureCounts(SIX))).toBe(true);
    expect(canApplyErasure(erasureCounts(search([], 0)))).toBe(false);
    expect(canApplyErasure(erasureCounts(search([match('held', 3, true)], 0)))).toBe(false);
    expect(canApplyErasure(erasureCounts(search([match('held', 3, true)], 1)))).toBe(true);
    expect(canApplyErasure(erasureCounts(search([], 0, 2)))).toBe(true);
  });
});

describe('the three modes', () => {
  test('are the design order and copy, and count the real matches', () => {
    const modes = erasureModes(6);
    expect(modes.map((m) => m.mode)).toEqual(['replace', 'removeLines', 'deleteSessions']);
    expect(modes.map((m) => m.label)).toEqual(['Replace the name', 'Remove their lines', 'Remove whole sessions']);
    expect(modes[1].description).toBe('Everything they said leaves the transcript and the outcome is rewritten.');
    expect(modes[2].description).toBe('All 6 sessions they appear in are deleted, recordings included.');
  });

  test('one session and no session read properly', () => {
    expect(erasureModes(1)[2].description).toBe('The session they appear in is deleted, recordings included.');
    expect(erasureModes(0)[2].description).toBe('Every session they appear in is deleted, recordings included.');
  });
});

describe('the held sentence', () => {
  test('counts the sessions on hold', () => {
    expect(heldSentence(1)).toBe(
      '1 session on hold will be skipped and listed in the receipt. A legal hold outranks a deletion request.',
    );
    expect(heldSentence(2)).toBe(
      '2 sessions on hold will be skipped and listed in the receipt. A legal hold outranks a deletion request.',
    );
  });

  test('says when nothing is on hold', () => {
    expect(heldSentence(0)).toBe('Nothing is on hold, so every match will be acted on.');
  });
});

describe('the confirmation', () => {
  const counts = erasureCounts(SIX);

  test('deleting says what goes and that it cannot be undone', () => {
    const copy = erasureConfirmCopy('deleteSessions', 'Bergman', counts);
    expect(copy.heading).toBe('Delete 5 sessions?');
    expect(copy.confirmLabel).toBe('Delete 5 sessions');
    expect(copy.body).toContain('The 5 sessions Bergman appears in, with recordings, transcripts and outcomes, are deleted.');
    expect(copy.body).toContain('1 voice print is deleted.');
    expect(copy.body).toContain('1 session on hold is skipped.');
    expect(copy.body).toContain('This cannot be undone.');
  });

  test('removing lines names the lines and the sessions', () => {
    const copy = erasureConfirmCopy('removeLines', 'Bergman', counts);
    expect(copy.heading).toBe('Remove 36 lines?');
    expect(copy.body).toContain('Everything Bergman said in 5 sessions leaves the transcripts');
  });

  test('replacing says what the name becomes', () => {
    const copy = erasureConfirmCopy('replace', 'Bergman', erasureCounts(search([match('a', 1)], 0)));
    expect(copy.heading).toBe('Replace the name?');
    expect(copy.body).toBe('Bergman becomes a neutral speaker in 1 session. This cannot be undone.');
  });
});

describe('the receipt sentence', () => {
  test('replace: the prototype sentence', () => {
    expect(receiptSentence(receipt({}))).toBe('Name replaced with a neutral speaker in 5 sessions; voice print deleted.');
  });

  test('replace with no voice print, and with one session', () => {
    expect(receiptSentence(receipt({ sessionsActed: 1, voicePrintsDeleted: 0 }))).toBe(
      'Name replaced with a neutral speaker in 1 session.',
    );
    expect(receiptSentence(receipt({ sessionsActed: 3, voicePrintsDeleted: 2 }))).toBe(
      'Name replaced with a neutral speaker in 3 sessions; 2 voice prints deleted.',
    );
  });

  test('replace with nothing but a voice print', () => {
    expect(receiptSentence(receipt({ sessionsActed: 0 }))).toBe('Voice print deleted.');
    expect(receiptSentence(receipt({ sessionsActed: 0, voicePrintsDeleted: 0 }))).toBe('Nothing was changed.');
  });

  test('remove lines counts lines, sessions and the outcomes queued', () => {
    expect(
      receiptSentence(receipt({ mode: 'removeLines', linesRemoved: 36, outcomesQueued: 5, voicePrintsDeleted: 0 })),
    ).toBe('36 lines removed from 5 sessions; 5 outcomes queued for rewriting.');
    expect(
      receiptSentence(receipt({ mode: 'removeLines', linesRemoved: 1, sessionsActed: 1, outcomesQueued: 1, voicePrintsDeleted: 0 })),
    ).toBe('1 line removed from 1 session; 1 outcome queued for rewriting.');
  });

  test('remove lines without outcomes says nothing of outcomes, and mentions a voice print apart', () => {
    expect(receiptSentence(receipt({ mode: 'removeLines', linesRemoved: 4 }))).toBe(
      '4 lines removed from 5 sessions. Voice print deleted.',
    );
  });

  test('delete sessions', () => {
    expect(receiptSentence(receipt({ mode: 'deleteSessions', voicePrintsDeleted: 0 }))).toBe(
      '5 sessions and their recordings deleted.',
    );
    expect(receiptSentence(receipt({ mode: 'deleteSessions', sessionsActed: 1, voicePrintsDeleted: 0 }))).toBe(
      '1 session and its recording deleted.',
    );
  });

  test('sessions skipped on hold are added, singular and plural', () => {
    const one = [{ meetingId: 'h', title: 'Kunde' }];
    expect(receiptSentence(receipt({ mode: 'deleteSessions', voicePrintsDeleted: 0, skippedHeld: one }))).toBe(
      '5 sessions and their recordings deleted. 1 session skipped — on legal hold.',
    );
    expect(
      receiptSentence(receipt({ mode: 'deleteSessions', voicePrintsDeleted: 0, skippedHeld: [...one, ...one] })),
    ).toContain('2 sessions skipped — on legal hold.');
  });

  test('outcomes that could not be rewritten are said plainly', () => {
    expect(receiptSentence(receipt({ mode: 'removeLines', linesRemoved: 9, outcomesBlanked: 2, voicePrintsDeleted: 0 }))).toBe(
      '9 lines removed from 5 sessions. 2 outcomes could not be rewritten and were cleared.',
    );
    expect(receiptSentence(receipt({ mode: 'removeLines', linesRemoved: 9, outcomesBlanked: 1, voicePrintsDeleted: 0 }))).toContain(
      '1 outcome could not be rewritten and was cleared.',
    );
  });

  test('other records and an unfinished request are reported', () => {
    expect(
      receiptSentence(receipt({ voicePrintsDeleted: 0, otherRecordsScrubbed: 3, complete: false })),
    ).toBe(
      'Name replaced with a neutral speaker in 5 sessions. 3 other records outside sessions cleaned. Not finished: run the request again to finish it.',
    );
  });

  test('acted on plus skipped are the matches', () => {
    const sentence = receiptSentence(
      receipt({ mode: 'deleteSessions', sessionsActed: 5, voicePrintsDeleted: 0, skippedHeld: [{ meetingId: 'h', title: 'Kunde' }] }),
    );
    expect(sentence).toContain('5 sessions');
    expect(sentence).toContain('1 session skipped');
  });

  test('a receipt lists the held sessions by title', () => {
    expect(receiptSkippedLine(receipt({}))).toBeNull();
    expect(
      receiptSkippedLine(
        receipt({
          skippedHeld: [
            { meetingId: 'a', title: 'Kunde: pris' },
            { meetingId: 'b', title: 'Atelier' },
          ],
        }),
      ),
    ).toBe('On hold: Kunde: pris, Atelier');
  });
});

describe('progress', () => {
  test('is a fraction, and never divides by zero', () => {
    expect(progressFraction(3, 6)).toBe(0.5);
    expect(progressFraction(0, 0)).toBe(0);
  });
});

function record(over: Partial<ProcessingRecord> = {}): ProcessingRecord {
  return {
    deviceKind: 'Mac',
    transcription: { engine: 'Whisper', model: 'large-v3', onDevice: true },
    outcome: { provider: 'ollama', model: 'llama3.2', onDevice: true, sendsTranscriptOffDevice: false },
    retention: { audio: '30d', text: 'keep' },
    destinations: [],
    encryptedAtRest: true,
    encryptedAtRestBy: 'fileVault',
    consentRegionsUsed: [],
    ...over,
  };
}

const CLOUD: PlanState = { ...FREE_PLAN, plan: 'cloud', features: { sync: true, model: false } };

function rows(r: ProcessingRecord, cloud = false): Record<string, string> {
  return Object.fromEntries(processingRecordRows(r, cloud).map((row) => [row.title, row.description]));
}

describe('the encryption claim', () => {
  test('is made only when the device showed it', () => {
    expect(storageSentence(record({ encryptedAtRest: true }), 'Mac')).toBe(
      'Application data, encrypted at rest by FileVault. Recordings deleted after 30 days. Transcripts are kept.',
    );
  });

  test('is not made when it is unknown, and the row says only what is true', () => {
    const sentence = storageSentence(record({ encryptedAtRest: null, encryptedAtRestBy: null }), 'iPad');
    expect(sentence).toBe('Application data on this iPad. Recordings deleted after 30 days. Transcripts are kept.');
    expect(sentence).not.toContain('encrypted');
  });

  test('is turned round when the disk is shown not to be encrypted', () => {
    expect(storageSentence(record({ encryptedAtRest: false, encryptedAtRestBy: 'fileVault' }), 'Mac')).toBe(
      'Application data on this Mac. The disk is not encrypted. Recordings deleted after 30 days. Transcripts are kept.',
    );
  });

  test('follows both schedules', () => {
    expect(storageSentence(record({ retention: { audio: 'keep', text: '90d' } }), 'Mac')).toContain(
      'Recordings are kept. Transcripts deleted after 90 days.',
    );
  });
});

describe('the processing record rows', () => {
  test('are the seven rows in the design order', () => {
    expect(processingRecordRows(record(), false).map((r) => r.title)).toEqual([
      'Controller',
      'Processing',
      'Legal basis',
      'Storage',
      'Recipients',
      'Transfers',
      'Training',
    ]);
  });

  test('everything on the device reads as the design copy', () => {
    const r = rows(record());
    expect(r.Controller).toBe('You. Skjald has no account and cannot see a single session.');
    expect(r.Processing).toBe('On this Mac. Transcription with Whisper large-v3, outcomes with llama3.2 through Ollama.');
    expect(r['Legal basis']).toBe('Your own notes: legitimate interest. Participants: consent where the country requires it.');
    expect(r.Recipients).toBe('None. No processor, no sub-processor, nothing transferred at all.');
    expect(r.Transfers).toBe('None. There is no third country to assess.');
    expect(r.Training).toBe('Your audio and text never train anything, here or elsewhere.');
  });

  test('names the parakeet model without repeating the engine', () => {
    expect(transcriptionLabel({ engine: 'Parakeet', model: 'parakeet-tdt-0.6b-v3', onDevice: true })).toBe('parakeet-tdt-0.6b-v3');
    expect(transcriptionLabel({ engine: 'Whisper', model: 'large-v3', onDevice: true })).toBe('Whisper large-v3');
  });

  test('names the outcome model by provider', () => {
    expect(outcomeModelLabel({ provider: 'builtin-ai', model: 'gemma3:1b', onDevice: true, sendsTranscriptOffDevice: false })).toBe(
      'the built-in model gemma3:1b',
    );
    expect(outcomeModelLabel({ provider: '', model: '', onDevice: true, sendsTranscriptOffDevice: false })).toBeNull();
    expect(
      rows(record({ outcome: { provider: '', model: '', onDevice: true, sendsTranscriptOffDevice: false } })).Processing,
    ).toBe('On this Mac. Transcription with Whisper large-v3. No outcome model is set up.');
  });

  test('a cloud outcome model is a recipient, honestly', () => {
    const r = rows(
      record({ outcome: { provider: 'claude', model: 'claude-sonnet', onDevice: false, sendsTranscriptOffDevice: true } }),
    );
    expect(r.Processing).toBe(
      'Transcription on this Mac with Whisper large-v3. Outcomes off this Mac, with claude-sonnet through Claude.',
    );
    expect(r.Recipients).toBe('Claude receives the transcript text to write outcomes.');
    expect(r.Recipients).not.toContain('None');
    expect(r.Transfers).toBe('To the recipients above. Skjald cannot tell which country they process it in.');
    expect(r.Training).not.toContain('here or elsewhere');
  });

  test('destinations are listed with what they receive', () => {
    const r = rows(
      record({
        destinations: [
          { name: 'Maskin', host: 'hooks.maskin.ai', sendsTranscript: false },
          { name: 'Slack', host: 'hooks.slack.com', sendsTranscript: true },
        ],
      }),
    );
    expect(r.Recipients).toBe(
      'Where you send a session: Maskin (hooks.maskin.ai, outcome only); Slack (hooks.slack.com, outcome and transcript).',
    );
    expect(r.Recipients).not.toContain('None');
  });

  test('cloud transcription sends audio away', () => {
    const r = rows(record({ transcription: { engine: 'Deepgram', model: 'nova', onDevice: false } }));
    expect(r.Recipients).toBe('Deepgram receives the audio to transcribe it.');
    expect(r.Processing).toContain('off this Mac');
  });

  test('the cloud copy appears only when Skjald Cloud is doing work', () => {
    expect(usesCloudWords(null)).toBe(false);
    expect(usesCloudWords(FREE_PLAN)).toBe(false);
    expect(usesCloudWords({ ...FREE_PLAN, plan: 'cloud' })).toBe(false);
    expect(usesCloudWords(CLOUD)).toBe(true);
    const r = rows(record(), true);
    expect(r.Controller).toBe('You. Skjald processes cloud words on your behalf.');
    expect(r.Recipients).toBe('Skjald as processor, EU region, for cloud words only. Audio never leaves this Mac.');
    expect(r.Transfers).toBe('None outside the EU.');
  });

  test('lists the countries whose consent wording was used', () => {
    expect(rows(record({ consentRegionsUsed: ['DE', 'DK', 'DE'] }))['Legal basis']).toBe(
      'Your own notes: legitimate interest. Participants: consent where the country requires it. Consent rules applied: DE, DK.',
    );
  });
});

function event(kind: AuditEvent['kind'], detail: AuditEvent['detail']): AuditEvent {
  return { at: '2026-09-30T14:02:00', kind, detail };
}

describe('the audit trail sentences', () => {
  test('started', () => {
    expect(auditSentence(event('started', { source: 'recording', languages: ['da', 'en'] }))).toBe('Session started · da, en');
    expect(auditSentence(event('started', { source: 'import', languages: [] }))).toBe('Session imported');
  });

  test('consent', () => {
    expect(auditSentence(event('consent', { region: 'DE', participants: 4, agreed: 3 }))).toBe(
      'Consent announced · DE · 3/4 agreed',
    );
    expect(auditSentence(event('consent', { region: 'DK', participants: 0, agreed: null }))).toBe('Consent announced · DK');
  });

  test('transcribed does not claim where, which is not recorded', () => {
    expect(auditSentence(event('transcribed', { lines: 118, status: 'complete', provider: null, model: null }))).toBe(
      'Transcribed · 118 lines',
    );
    expect(auditSentence(event('transcribed', { lines: 1, status: 'partial' }))).toBe('Transcribed in part · 1 line');
    expect(auditSentence(event('transcribed', { lines: 0, status: 'failed', failure: 'Model missing' }))).toBe(
      'Transcription failed · Model missing',
    );
  });

  test('edited', () => {
    expect(auditSentence(event('edited', { lines: 3 }))).toBe('Transcript corrected · 3 lines');
  });

  test('outcome written', () => {
    expect(
      auditSentence(event('outcomeWritten', { status: 'completed', provider: 'builtin-ai', onDevice: true, notesMerged: 2 })),
    ).toBe('Outcome written · local model · 2 notes merged');
    expect(auditSentence(event('outcomeWritten', { status: 'completed', provider: 'claude', onDevice: false, notesMerged: 0 }))).toBe(
      'Outcome written · Claude',
    );
    expect(auditSentence(event('outcomeWritten', { status: 'failed', provider: null, onDevice: null, notesMerged: 1 }))).toBe(
      'Outcome failed · 1 note merged',
    );
  });

  test('outcome sent does not claim who clicked', () => {
    expect(
      auditSentence(event('outcomeSent', { destination: 'Maskin', status: 'success', sent: 'textOnly', event: 'outcome.created', trigger: null })),
    ).toBe('Outcome sent to Maskin · text only');
    expect(
      auditSentence(
        event('outcomeSent', { destination: 'Maskin', status: 'success', sent: 'withTranscript', consentIncluded: true, event: 'outcome.updated' }),
      ),
    ).toBe('Outcome sent to Maskin · with transcript · consent included');
    expect(auditSentence(event('outcomeSent', { destination: 'Maskin', status: 'failed', attempts: 3 }))).toBe(
      'Outcome could not be sent to Maskin · 3 attempts',
    );
    expect(auditSentence(event('outcomeSent', { destination: 'Maskin', status: 'pending', event: 'transcription.completed' }))).toBe(
      'Transcript waiting to be sent to Maskin',
    );
  });

  test('erased never carries a name', () => {
    expect(auditSentence(event('erased', { mode: 'removeLines', linesRemoved: 12, mentionsReplaced: 2, held: false }))).toBe(
      'Lines removed · 12 lines · 2 mentions replaced',
    );
    expect(auditSentence(event('erased', { mode: 'replace', linesRemoved: 0, mentionsReplaced: 1, held: false }))).toBe(
      'Name replaced · 1 mention replaced',
    );
    expect(auditSentence(event('erased', { mode: 'replace', held: true }))).toBe('Erasure request skipped · on legal hold');
  });

  test('a missing fact is left out rather than guessed', () => {
    expect(auditSentence(event('transcribed', {}))).toBe('Transcribed');
    expect(auditSentence(event('outcomeSent', { status: 'success' }))).toBe('Outcome sent to a destination · text only');
  });
});

describe('the audit trail times', () => {
  test('are the clock time on the first event day and carry the date on another', () => {
    expect(auditTime('2026-09-30T14:02:00', '2026-09-30T13:00:00')).toBe('14:02');
    expect(auditTime('2026-10-01T09:05:00', '2026-09-30T13:00:00')).toBe('1 Oct 09:05');
  });
});
