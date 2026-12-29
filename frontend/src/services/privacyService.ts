import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { RetentionPeriod } from './sessionService';

/**
 * Privacy & data > "Someone asked to be removed" and "Processing record" (Rust: `src/privacy`).
 * Everything here runs on the device. The searched name travels only to `api_erasure_*` and is
 * never stored: a receipt records counts and dates, not who asked.
 */

export type ErasureMode = 'replace' | 'removeLines' | 'deleteSessions';

/** One session a name appears in. `held` sessions are skipped by an erasure. */
export interface ErasureMatch {
  meetingId: string;
  title: string;
  startedAt: string;
  lineCount: number;
  mentionCount: number;
  held: boolean;
}

export interface ErasureSearch {
  query: string;
  matches: ErasureMatch[];
  /** Lines across every match, held or not. */
  totalLines: number;
  voicePrints: number;
  /** Occurrences outside any session: dictations and vocabulary entries. */
  otherMentions: number;
}

export interface ErasureReceipt {
  id: string;
  appliedAt: string;
  mode: ErasureMode;
  sessionsActed: number;
  linesRemoved: number;
  mentionsReplaced: number;
  outcomesQueued: number;
  outcomesBlanked: number;
  voicePrintsDeleted: number;
  /** Dictations scrubbed and vocabulary entries removed. */
  otherRecordsScrubbed: number;
  skippedHeld: { meetingId: string; title: string }[];
  /** False when a session could not be finished: running the request again finishes it. */
  complete: boolean;
}

/** Emitted by `api_erasure_apply` as it works through the sessions. */
export interface ErasureProgress {
  done: number;
  total: number;
}

export interface ProcessingRecord {
  /** "iPhone" | "iPad" | "Mac" | "computer". */
  deviceKind: string;
  transcription: {
    /** "Whisper", "Parakeet", or a cloud service's own name. */
    engine: string;
    model: string;
    /** False when audio is sent to a cloud transcription service. */
    onDevice: boolean;
  };
  outcome: {
    /** The provider key as stored ("builtin-ai", "ollama", "claude"...); empty when none is set up. */
    provider: string;
    model: string;
    onDevice: boolean;
    sendsTranscriptOffDevice: boolean;
  };
  retention: { audio: RetentionPeriod; text: RetentionPeriod };
  /** Enabled destinations, where outcomes can be sent. */
  destinations: { name: string; host: string; sendsTranscript: boolean }[];
  /** True only when the device can be shown to encrypt the volume (FileVault); false when shown not to; null when unknown. */
  encryptedAtRest: boolean | null;
  /**
   * What `encryptedAtRest` rests on: "fileVault" (Mac), "dataProtection" (iPhone/iPad: passcode set
   * and the app's files read back with the iOS protection class), "passcode" (iPhone/iPad with no
   * passcode, `encryptedAtRest` false), or null when unknown.
   */
  encryptedAtRestBy: string | null;
  /** iPhone/iPad: whether a passcode is set; null elsewhere or when iOS cannot say. */
  passcodeSet?: boolean | null;
  /** Countries whose consent wording was used in a saved session. */
  consentRegionsUsed: string[];
  /** Where the audio is processed: what happens, so "device" while cloud processing is unavailable. */
  processOn: 'device' | 'cloud';
}

export type AuditKind = 'started' | 'consent' | 'transcribed' | 'edited' | 'outcomeWritten' | 'outcomeSent' | 'erased';

export interface AuditEvent {
  at: string;
  kind: AuditKind;
  /** Facts about the event, never transcript text. Keys depend on `kind`. */
  detail: Record<string, unknown>;
}

/** What `api_delete_everything` did. Nothing is skipped silently: held sessions and leftovers are counted. */
export interface WipeReport {
  sessionsDeleted: number;
  /** Sessions on legal hold, kept. */
  sessionsHeld: number;
  /** Session folders still on disk (outside the recordings folders, or holding files Skjald did not write). */
  foldersLeft: number;
  /** Sessions whose folder could not be found on disk at all; nothing was removed for them. */
  foldersNotFound: number;
  /** Leftover folders no session pointed at, swept out of the recordings folders. */
  orphanFoldersRemoved: number;
  vocabularyDeleted: number;
  dictationsDeleted: number;
  voicesDeleted: number;
}

/** Subscribes to a progress event; the returned function unsubscribes, even before the subscription resolved. */
function subscribe(event: string, handler: (progress: ErasureProgress) => void): () => void {
  let off: (() => void) | null = null;
  let cancelled = false;
  listen<ErasureProgress>(event, (e) => handler(e.payload))
    .then((unlisten) => {
      if (cancelled) unlisten();
      else off = unlisten;
    })
    .catch(() => console.warn(`[privacy] could not listen for ${event}`));
  return () => {
    cancelled = true;
    off?.();
  };
}

/** What forgetting the voice prints removed: how many voices had one. */
export interface ForgetVoicePrintsReport {
  voicePrintsDeleted: number;
}

export const privacyService = {
  /** Whether naming a voice stores a voice print, and later meetings recognise it. On by default. */
  getRememberVoices: (): Promise<boolean> => invoke('get_remember_voices'),

  /** Off stops new voice prints and matching; the ones already kept stay until they are forgotten. */
  setRememberVoices: (enabled: boolean): Promise<void> => invoke('set_remember_voices', { enabled }),

  /** Deletes every voice print. Names and transcribed lines stay. */
  forgetVoicePrints: (): Promise<ForgetVoicePrintsReport> => invoke('forget_voice_prints'),

  searchErasure: (query: string): Promise<ErasureSearch> => invoke('api_erasure_search', { query }),

  applyErasure: (query: string, mode: ErasureMode): Promise<ErasureReceipt> =>
    invoke('api_erasure_apply', { query, mode }),

  listErasureReceipts: (): Promise<ErasureReceipt[]> => invoke('api_list_erasure_receipts'),

  /** Subscribes to `erasure-progress`; the returned function unsubscribes, even before the subscription resolved. */
  onErasureProgress: (handler: (progress: ErasureProgress) => void): (() => void) => subscribe('erasure-progress', handler),

  /**
   * "Delete everything". `confirmation` is the phrase the person typed; the core checks it too
   * and refuses anything else. Sessions on legal hold are kept and counted in the report.
   */
  deleteEverything: (confirmation: string): Promise<WipeReport> => invoke('api_delete_everything', { confirmation }),

  /** Subscribes to `wipe-progress` (sessions removed so far), like `onErasureProgress`. */
  onWipeProgress: (handler: (progress: ErasureProgress) => void): (() => void) => subscribe('wipe-progress', handler),

  getProcessingRecord: (): Promise<ProcessingRecord> => invoke('api_get_processing_record'),

  getAuditTrail: (meetingId: string): Promise<AuditEvent[]> => invoke('api_get_audit_trail', { meetingId }),
};
