import { format } from 'date-fns';
import type {
  AuditEvent,
  ErasureMatch,
  ErasureMode,
  ErasureReceipt,
  ErasureSearch,
  ProcessingRecord,
  WipeReport,
} from '@/services/privacyService';
import type { PlanState } from '@/services/planState';
import { RETENTION_OPTIONS, formatBytes, plural } from './retention';

/**
 * Privacy & data > "Someone asked to be removed": the wording and the small calculations, pure
 * so they can be tested without a DOM. The copy is the prototype's (`erase`, `EMODES`), with the
 * numbers taken from the search and from the receipt. Nothing here keeps the name that was
 * searched beyond the call it is passed to.
 */

/**
 * What a replaced name becomes: a fresh "Speaker N" in each session, so a person cannot be
 * followed from one session to the next by their placeholder.
 */
const REPLACEMENT_SPEAKER = 'a neutral speaker';

/** The backend refuses a shorter name: one letter would match nearly everything. */
export const ERASE_MIN_LENGTH = 2;

export const ERASE_HINT = 'Type a name to see where it appears.';
export const ERASE_TOO_SHORT = 'Type at least two characters of the name.';
export const ERASE_NO_MATCH = 'No one by that name appears.';
export const ERASE_APPLY_NOTE = 'A receipt of the request is kept, without the name, so you can show what was done and when.';

/** "Bergman · 6 sessions · 41 lines · 1 voice print", or "No one by that name appears.". */
export function searchResultLine(search: ErasureSearch): string {
  const sessions = search.matches.length;
  if (sessions === 0 && search.voicePrints === 0 && search.otherMentions === 0) return ERASE_NO_MATCH;
  return [
    search.query,
    sessions === 0 ? 'no meetings' : plural(sessions, 'meeting', 'meetings'),
    plural(search.totalLines, 'line', 'lines'),
    plural(search.voicePrints, 'voice print', 'voice prints'),
    search.otherMentions > 0 ? plural(search.otherMentions, 'other record', 'other records') : null,
  ]
    .filter((part): part is string => part !== null)
    .join(' · ');
}

/** What an erasure would act on: matches on hold are left alone. */
export interface ErasureCounts {
  /** Every session the name appears in, held or not. */
  matched: number;
  /** Sessions that will be acted on. */
  sessions: number;
  /** Lines in those sessions. */
  lines: number;
  held: number;
  voicePrints: number;
  /** Dictations and vocabulary entries, which are cleaned whatever the mode. */
  otherRecords: number;
}

function linesIn(matches: readonly ErasureMatch[]): number {
  return matches.reduce((sum, m) => sum + m.lineCount, 0);
}

export function erasureCounts(search: ErasureSearch | null): ErasureCounts {
  const matches = search?.matches ?? [];
  const open = matches.filter((m) => !m.held);
  return {
    matched: matches.length,
    sessions: open.length,
    lines: linesIn(open),
    held: matches.length - open.length,
    voicePrints: search?.voicePrints ?? 0,
    otherRecords: search?.otherMentions ?? 0,
  };
}

export interface ErasureModeOption {
  mode: ErasureMode;
  label: string;
  description: string;
}

/** The three modes, in the design's order. The last one's description counts the real matches. */
export function erasureModes(matched: number): ErasureModeOption[] {
  const sessions =
    matched === 0
      ? 'Every meeting they appear in is deleted, recordings included.'
      : matched === 1
        ? 'The meeting they appear in is deleted, recordings included.'
        : `All ${matched} meetings they appear in are deleted, recordings included.`;
  return [
    {
      mode: 'replace',
      label: 'Replace the name',
      description: `Their lines stay, attributed to ${REPLACEMENT_SPEAKER}. The meetings still read.`,
    },
    {
      mode: 'removeLines',
      label: 'Remove their lines',
      description: 'Everything they said leaves the transcripts and the outcomes are rewritten.',
    },
    { mode: 'deleteSessions', label: 'Remove whole meetings', description: sessions },
  ];
}

/** "1 session on hold will be skipped and listed in the receipt. ...", or that nothing is on hold. */
export function heldSentence(held: number): string {
  if (held === 0) return 'Nothing is on hold, so every match will be acted on.';
  return `${plural(held, 'meeting', 'meetings')} on hold will be skipped and listed in the receipt. A legal hold outranks a deletion request.`;
}

/**
 * The button's label, with the real number (prototype `removeCta`): "Replace the name in 6
 * meetings", "Remove their lines from 6 meetings", "Delete 6 meetings". With no meeting to act
 * on, only a voice print or records outside meetings are left, and the label says so.
 */
export function applyLabel(mode: ErasureMode, counts: ErasureCounts): string {
  if (counts.sessions === 0) return 'Clean up the other records';
  const meetings = plural(counts.sessions, 'meeting', 'meetings');
  switch (mode) {
    case 'replace':
      return `Replace the name in ${meetings}`;
    case 'removeLines':
      return `Remove their lines from ${meetings}`;
    case 'deleteSessions':
      return `Delete ${meetings}`;
  }
}

/**
 * Whether there is anything to do. A voice print and the records outside sessions are dealt
 * with whatever the mode, so they are a reason to run it even with no session to act on.
 */
export function canApplyErasure(counts: ErasureCounts): boolean {
  return counts.sessions > 0 || counts.voicePrints > 0 || counts.otherRecords > 0;
}

export interface ErasureConfirmCopy {
  heading: string;
  body: string;
  confirmLabel: string;
}

const CANNOT_UNDO = 'This cannot be undone.';

function isAre(n: number): string {
  return n === 1 ? 'is' : 'are';
}

function heldNote(held: number): string {
  return held > 0 ? ` ${plural(held, 'meeting', 'meetings')} on hold ${isAre(held)} skipped.` : '';
}

/** What goes with any mode: the voice print, and mentions outside sessions. */
function alsoNote(counts: ErasureCounts): string {
  const parts: string[] = [];
  if (counts.voicePrints > 0) {
    parts.push(`${plural(counts.voicePrints, 'voice print', 'voice prints')} ${isAre(counts.voicePrints)} deleted.`);
  }
  if (counts.otherRecords > 0) {
    parts.push(`${plural(counts.otherRecords, 'other record', 'other records')} outside meetings ${isAre(counts.otherRecords)} cleaned.`);
  }
  return parts.map((part) => ` ${part}`).join('');
}

/**
 * The question asked before anything is changed. It names the person, since that is what the
 * user needs to check, and it is gone with the dialog: the name is not kept.
 */
export function erasureConfirmCopy(mode: ErasureMode, name: string, counts: ErasureCounts): ErasureConfirmCopy {
  const confirmLabel = applyLabel(mode, counts);
  const sessions = plural(counts.sessions, 'meeting', 'meetings');
  const tail = `${alsoNote(counts)}${heldNote(counts.held)} ${CANNOT_UNDO}`;
  switch (mode) {
    case 'replace':
      return {
        heading: 'Replace the name?',
        body: `${name} becomes ${REPLACEMENT_SPEAKER} in ${sessions}.${tail}`,
        confirmLabel,
      };
    case 'removeLines':
      return {
        heading: `Remove ${plural(counts.lines, 'line', 'lines')}?`,
        body: `Everything ${name} said in ${sessions} leaves the transcripts, and the outcomes are rewritten.${tail}`,
        confirmLabel,
      };
    case 'deleteSessions':
      return {
        heading: `Delete ${sessions}?`,
        body: `${counts.sessions === 1 ? 'The meeting' : `The ${counts.sessions} meetings`} ${name} appears in, with recordings, transcripts and outcomes, ${isAre(counts.sessions)} deleted.${tail} Anything already sent stays where it went.`,
        confirmLabel,
      };
  }
}

/** "3 of 6" while it works. */
export function progressLine(done: number, total: number): string {
  return `${done} of ${total}`;
}

/** Sessions already dealt with over sessions to deal with, 0 to 1. */
export function progressFraction(done: number, total: number): number {
  return total > 0 ? done / total : 0;
}

function sentenceCase(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/**
 * What a receipt says was done, from its own counts: "41 lines removed from 5 sessions; 5
 * outcomes queued for rewriting." plus, when there are any, the voice prints and other records
 * cleaned, the sessions skipped on legal hold and the outcomes that could not be rewritten.
 * Sessions acted on plus sessions skipped are the matches.
 */
export function receiptSentence(receipt: ErasureReceipt): string {
  const sessions = plural(receipt.sessionsActed, 'meeting', 'meetings');
  const voicePrints =
    receipt.voicePrintsDeleted === 0
      ? null
      : receipt.voicePrintsDeleted === 1
        ? 'voice print deleted'
        : `${receipt.voicePrintsDeleted} voice prints deleted`;
  let main: string;
  let separateVoicePrints = voicePrints;
  switch (receipt.mode) {
    case 'replace':
      if (receipt.sessionsActed === 0) {
        main = voicePrints ? sentenceCase(voicePrints) : 'Nothing was changed';
      } else {
        main = `Name replaced with ${REPLACEMENT_SPEAKER} in ${sessions}${voicePrints ? `; ${voicePrints}` : ''}`;
      }
      separateVoicePrints = null;
      break;
    case 'removeLines': {
      const lines = `${plural(receipt.linesRemoved, 'line', 'lines')} removed from ${sessions}`;
      main =
        receipt.outcomesQueued > 0
          ? `${lines}; ${plural(receipt.outcomesQueued, 'outcome', 'outcomes')} queued for rewriting`
          : lines;
      break;
    }
    case 'deleteSessions':
      main =
        receipt.sessionsActed === 1
          ? '1 meeting and its recording deleted'
          : `${sessions} and their recordings deleted`;
      break;
  }
  const skipped = receipt.skippedHeld.length;
  return [
    `${main}.`,
    separateVoicePrints ? `${sentenceCase(separateVoicePrints)}.` : null,
    receipt.otherRecordsScrubbed > 0
      ? `${plural(receipt.otherRecordsScrubbed, 'other record', 'other records')} outside meetings cleaned.`
      : null,
    skipped > 0 ? `${plural(skipped, 'meeting', 'meetings')} skipped — on legal hold.` : null,
    receipt.outcomesBlanked > 0
      ? `${plural(receipt.outcomesBlanked, 'outcome', 'outcomes')} could not be rewritten and ${receipt.outcomesBlanked === 1 ? 'was' : 'were'} cleared.`
      : null,
    receipt.complete ? null : 'Not finished: run the request again to finish it.',
  ]
    .filter((part): part is string => part !== null)
    .join(' ');
}

/** The receipt list's heading for one receipt. */
export function receiptTitle(mode: ErasureMode): string {
  switch (mode) {
    case 'replace':
      return 'Name replaced';
    case 'removeLines':
      return 'Lines removed';
    case 'deleteSessions':
      return 'Meetings deleted';
  }
}

/** "On hold: Kunde: pris og leveringstid", or null when nothing was skipped. */
export function receiptSkippedLine(receipt: ErasureReceipt): string | null {
  if (receipt.skippedHeld.length === 0) return null;
  return `On hold: ${receipt.skippedHeld.map((s) => s.title).join(', ')}`;
}

/** "12 Aug · 14:02". */
export function receiptWhen(iso: string): string {
  return format(new Date(iso), 'd MMM · HH:mm');
}

/**
 * Processing record: the facts a record of processing asks for, from what the app really does
 * rather than from the design's sample. Where a fact is not known it is left out or worded as
 * what is known; nothing is claimed that the device did not report.
 */

export interface RecordRow {
  title: string;
  description: string;
}

/** Skjald Cloud is doing work for this user: on the Cloud plan with a cloud feature switched on. */
export function usesCloudWords(plan: PlanState | null): boolean {
  return plan !== null && plan.plan === 'cloud' && (plan.features.sync || plan.features.model);
}

const PROVIDER_LABELS: Record<string, string> = {
  openai: 'OpenAI',
  claude: 'Claude',
  groq: 'Groq',
  ollama: 'Ollama',
  openrouter: 'OpenRouter',
  'custom-openai': 'a custom endpoint',
};

const BUILT_IN_PROVIDERS: readonly string[] = ['builtin-ai', 'local-llama', 'localllama'];

function providerLabel(provider: string): string {
  return PROVIDER_LABELS[provider.toLowerCase()] ?? provider;
}

/** "Whisper large-v3", "parakeet-tdt-0.6b-v3": the engine is named unless the model already says it. */
export function transcriptionLabel({ engine, model }: ProcessingRecord['transcription']): string {
  if (!model) return sentenceCase(engine);
  if (!engine || model.toLowerCase().includes(engine.toLowerCase())) return model;
  return `${sentenceCase(engine)} ${model}`;
}

/** "llama3.2 through Ollama", "the built-in model gemma3:1b"; null when no outcome model is set. */
export function outcomeModelLabel({ provider, model }: ProcessingRecord['outcome']): string | null {
  if (!provider) return null;
  if (BUILT_IN_PROVIDERS.includes(provider.toLowerCase())) {
    return model ? `the built-in model ${model}` : 'the built-in model';
  }
  const label = providerLabel(provider);
  return model ? `${model} through ${label}` : label;
}

/** What is true when audio is processed by Skjald Cloud (`processOn === 'cloud'`). Pinned by tests. */
export const CLOUD_PROCESSING_SENTENCE =
  'The audio is uploaded to Skjald Cloud, which sends it in pieces to OpenRouter to be transcribed and the outcome written.';
export const CLOUD_RETENTION_SENTENCE =
  'The service deletes the audio when transcription ends, and the result within 24 hours or when this app deletes the job.';
export const CLOUD_REGION_SENTENCE = 'Not pinned to a region: processing is not limited to the EU.';

function processingSentence(record: ProcessingRecord, device: string): string {
  if (record.processOn === 'cloud') return `Off this ${device}, by Skjald Cloud. ${CLOUD_PROCESSING_SENTENCE}`;
  const transcription = transcriptionLabel(record.transcription);
  const outcome = outcomeModelLabel(record.outcome);
  const { transcription: t, outcome: o } = record;
  if (t.onDevice && o.onDevice) {
    return outcome
      ? `On this ${device}. Transcription with ${transcription}, outcomes with ${outcome}.`
      : `On this ${device}. Transcription with ${transcription}. No outcome model is set up.`;
  }
  const first = t.onDevice
    ? `Transcription on this ${device} with ${transcription}.`
    : `Transcription with ${transcription}, off this ${device}.`;
  const second = o.onDevice
    ? outcome
      ? `Outcomes on this ${device} with ${outcome}.`
      : 'No outcome model is set up.'
    : `Outcomes off this ${device}, with ${outcome}.`;
  return `${first} ${second}`;
}

function periodPhrase(period: ProcessingRecord['retention']['audio']): string {
  return (RETENTION_OPTIONS.find((o) => o.value === period)?.label ?? period).toLowerCase();
}

/**
 * The Storage row. "Encrypted at rest" is a claim about disk encryption and is made only when
 * the device showed it (`encryptedAtRest === true`), naming what does the encrypting; when it is
 * shown to be off the row says so, and when it cannot be known the row says nothing about it.
 */
export function storageSentence(record: ProcessingRecord, device: string): string {
  const { audio, text } = record.retention;
  let data: string;
  if (record.encryptedAtRest === true) {
    const by =
      record.encryptedAtRestBy === 'fileVault'
        ? ' by FileVault'
        : record.encryptedAtRestBy === 'dataProtection'
          ? ' by iOS Data Protection'
          : '';
    data = `Application data, encrypted at rest${by}.`;
  } else if (record.encryptedAtRest === false && record.encryptedAtRestBy === 'passcode') {
    data = `Application data on this ${device}. Set a passcode so iOS can encrypt what is stored on this ${device}.`;
  } else if (record.encryptedAtRest === false) {
    data = `Application data on this ${device}. The disk is not encrypted.`;
  } else {
    data = `Application data on this ${device}.`;
  }
  const recordings = audio === 'keep' ? 'Recordings are kept.' : `Recordings deleted after ${periodPhrase(audio)}.`;
  const transcripts = text === 'keep' ? 'Transcripts are kept.' : `Transcripts deleted after ${periodPhrase(text)}.`;
  const service = record.processOn === 'cloud' ? ` ${CLOUD_RETENTION_SENTENCE}` : '';
  return `${data} ${recordings} ${transcripts}${service}`;
}

/** Whether anything besides this device receives data: cloud transcription, an outcome model off the device, or a destination. */
function hasOtherRecipients(record: ProcessingRecord): boolean {
  return record.destinations.length > 0 || record.outcome.sendsTranscriptOffDevice || !record.transcription.onDevice;
}

function destinationLabel(d: ProcessingRecord['destinations'][number]): string {
  return `${d.name} (${d.host}, ${d.sendsTranscript ? 'outcome and transcript' : 'outcome only'})`;
}

function recipientsSentence(record: ProcessingRecord, device: string, cloud: boolean): string {
  if (!cloud && !hasOtherRecipients(record)) {
    return 'None. No processor, no sub-processor, nothing transferred at all.';
  }
  const parts: string[] = [];
  if (record.processOn === 'cloud') {
    parts.push(
      'Skjald Cloud receives the audio. It uses OpenRouter as a sub-processor, which may pass requests to an upstream model provider it chooses. The transcript text goes to a language model to write the outcome.',
    );
  } else if (cloud) {
    parts.push(`Skjald Cloud, for the cloud features you switched on. Audio stays on this ${device}.`);
  }
  if (!record.transcription.onDevice && record.processOn !== 'cloud') {
    parts.push(`${sentenceCase(record.transcription.engine)} receives the audio to transcribe it.`);
  }
  if (record.outcome.sendsTranscriptOffDevice && record.processOn !== 'cloud') {
    parts.push(`${sentenceCase(providerLabel(record.outcome.provider))} receives the transcript text to write outcomes.`);
  }
  if (record.destinations.length > 0) {
    parts.push(`Where you send a session: ${record.destinations.map(destinationLabel).join('; ')}.`);
  }
  return parts.join(' ');
}

function transfersSentence(record: ProcessingRecord, cloud: boolean): string {
  if (record.processOn === 'cloud') return `${CLOUD_REGION_SENTENCE} Skjald cannot tell which country the providers process it in.`;
  if (hasOtherRecipients(record)) return 'To the recipients above. Skjald cannot tell which country they process it in.';
  return cloud ? 'Not pinned to a region, so not limited to the EU.' : 'None. There is no third country to assess.';
}

function trainingSentence(record: ProcessingRecord): string {
  if (record.processOn === 'cloud') {
    return 'Skjald never trains anything on your audio or text. What OpenRouter and the model providers do with it is under their own terms.';
  }
  if (hasOtherRecipients(record)) {
    return 'Skjald never trains anything on your audio or text. What the recipients above do with it is under their own terms.';
  }
  return 'Your audio and text never train anything, here or elsewhere.';
}

function legalBasisSentence(record: ProcessingRecord): string {
  const base = 'Your own notes: legitimate interest. Participants: consent where the country requires it.';
  const regions = [...new Set(record.consentRegionsUsed)];
  return regions.length > 0 ? `${base} Consent rules applied: ${regions.join(', ')}.` : base;
}

/** The Processing record card's seven rows. `cloud` is `usesCloudWords(plan)`. */
export function processingRecordRows(record: ProcessingRecord, cloud: boolean): RecordRow[] {
  const device = record.deviceKind;
  return [
    {
      title: 'Controller',
      description: record.processOn === 'cloud'
        ? 'You. Skjald Cloud processes this meeting on your behalf. The roles are pending legal sign-off.'
        : cloud
        ? 'You. Skjald processes cloud words on your behalf.'
        : 'You. Skjald has no account and cannot see a single session.',
    },
    { title: 'Processing', description: processingSentence(record, device) },
    { title: 'Legal basis', description: legalBasisSentence(record) },
    { title: 'Storage', description: storageSentence(record, device) },
    { title: 'Recipients', description: recipientsSentence(record, device, cloud) },
    { title: 'Transfers', description: transfersSentence(record, cloud) },
    { title: 'Training', description: trainingSentence(record) },
  ];
}

/**
 * Audit trail: one sentence per event, built from the facts the backend derives from what the
 * app already stores (`api_get_audit_trail`). A fact the backend does not know is left out, not
 * guessed: a session does not record which engine transcribed it or whether an outcome was sent
 * by a click or by a rule, so the sentences do not say "locally" or "your click".
 */

type Detail = AuditEvent['detail'];

function detailNumber(detail: Detail, key: string): number | null {
  const value = detail[key];
  return typeof value === 'number' ? value : null;
}

function detailText(detail: Detail, key: string): string | null {
  const value = detail[key];
  return typeof value === 'string' && value !== '' ? value : null;
}

function detailFlag(detail: Detail, key: string): boolean | null {
  const value = detail[key];
  return typeof value === 'boolean' ? value : null;
}

function detailList(detail: Detail, key: string): string[] {
  const value = detail[key];
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === 'string') : [];
}

function joinParts(parts: readonly (string | null)[]): string {
  return parts.filter((part): part is string => part !== null).join(' · ');
}

function outcomeWhere(detail: Detail): string | null {
  const provider = detailText(detail, 'provider');
  const onDevice = detailFlag(detail, 'onDevice');
  if (onDevice === true) return 'local model';
  return provider ? providerLabel(provider) : null;
}

function outcomeHeading(status: string | null): string {
  switch (status) {
    case 'completed':
      return 'Outcome written';
    case 'failed':
    case 'error':
      return 'Outcome failed';
    case 'cancelled':
      return 'Outcome cancelled';
    default:
      return 'Outcome being written';
  }
}

/** "Session started · da, en", "Transcribed · 118 lines", "Outcome sent to Maskin · text only". */
export function auditSentence(event: AuditEvent): string {
  const { detail } = event;
  switch (event.kind) {
    case 'started': {
      const languages = detailList(detail, 'languages');
      return joinParts([
        detailText(detail, 'source') === 'import' ? 'Session imported' : 'Session started',
        languages.length > 0 ? languages.join(', ') : null,
      ]);
    }
    case 'consent': {
      const agreed = detailNumber(detail, 'agreed');
      const participants = detailNumber(detail, 'participants');
      return joinParts([
        'Consent announced',
        detailText(detail, 'region'),
        agreed !== null && participants !== null ? `${agreed}/${participants} agreed` : null,
      ]);
    }
    case 'transcribed': {
      const status = detailText(detail, 'status');
      const lines = detailNumber(detail, 'lines');
      if (status === 'failed') return joinParts(['Transcription failed', detailText(detail, 'failure')]);
      return joinParts([
        status === 'partial' ? 'Transcribed in part' : 'Transcribed',
        lines !== null ? plural(lines, 'line', 'lines') : null,
        detailText(detail, 'model'),
      ]);
    }
    case 'edited': {
      const lines = detailNumber(detail, 'lines');
      return joinParts(['Transcript corrected', lines !== null ? plural(lines, 'line', 'lines') : null]);
    }
    case 'outcomeWritten': {
      const notes = detailNumber(detail, 'notesMerged');
      return joinParts([
        outcomeHeading(detailText(detail, 'status')),
        outcomeWhere(detail),
        notes !== null && notes > 0 ? `${plural(notes, 'note', 'notes')} merged` : null,
      ]);
    }
    case 'outcomeSent': {
      const destination = detailText(detail, 'destination') ?? 'a destination';
      const status = detailText(detail, 'status');
      const attempts = detailNumber(detail, 'attempts');
      const thing = detailText(detail, 'event') === 'transcription.completed' ? 'Transcript' : 'Outcome';
      if (status === 'success') {
        return joinParts([
          `${thing} sent to ${destination}`,
          detailText(detail, 'sent') === 'withTranscript' ? 'with transcript' : 'text only',
          detailFlag(detail, 'consentIncluded') ? 'consent included' : null,
        ]);
      }
      if (status === 'pending') return `${thing} waiting to be sent to ${destination}`;
      return joinParts([
        `${thing} could not be sent to ${destination}`,
        attempts !== null && attempts > 1 ? `${attempts} attempts` : null,
      ]);
    }
    case 'erased': {
      if (detailFlag(detail, 'held')) return 'Erasure request skipped · on legal hold';
      const lines = detailNumber(detail, 'linesRemoved');
      const mentions = detailNumber(detail, 'mentionsReplaced');
      return joinParts([
        detailText(detail, 'mode') === 'removeLines' ? 'Lines removed' : 'Name replaced',
        lines !== null && lines > 0 ? plural(lines, 'line', 'lines') : null,
        mentions !== null && mentions > 0 ? `${plural(mentions, 'mention', 'mentions')} replaced` : null,
      ]);
    }
  }
}

/** "14:02", or "12 Aug 14:02" when the event is on another day than the trail's first. */
export function auditTime(at: string, firstAt: string): string {
  const when = new Date(at);
  const first = new Date(firstAt);
  const sameDay = format(when, 'yyyy-MM-dd') === format(first, 'yyyy-MM-dd');
  return format(when, sameDay ? 'HH:mm' : 'd MMM HH:mm');
}

/** "12 Aug · 14:02", under a session's title in the picker. */
export function sessionOptionNote(startedAt: string): string {
  return format(new Date(startedAt), 'd MMM · HH:mm');
}

/**
 * Privacy > the status card and Settings' footer: what this device does with the data, said from
 * the processing record (`api_get_processing_record`) rather than assumed. Nothing here claims
 * more than the record shows: a cloud transcription or outcome model changes the sentence.
 */

/** Who besides this device gets what, as one sentence; null when nothing leaves on its own. */
function whatLeaves(record: ProcessingRecord): string | null {
  const { transcription: t, outcome: o } = record;
  if (record.processOn === 'cloud') {
    return `The audio is uploaded to Skjald Cloud and OpenRouter to be transcribed and written up. The service deletes it when transcription ends and the result within 24 hours. ${CLOUD_REGION_SENTENCE}`;
  }
  if (!t.onDevice) return `The audio goes to ${sentenceCase(t.engine)} to be transcribed.`;
  if (!o.onDevice || o.sendsTranscriptOffDevice) {
    return `The transcript text goes to ${providerLabel(o.provider)} to write outcomes. The audio stays here.`;
  }
  return null;
}

/**
 * The status card's line (prototype: "137 meetings, 71 hours of audio, all on this phone.
 * Nothing has left it."). The count and the size are the device's (`api_get_storage`; hours of
 * audio are not known), and the second sentence follows the record: `leaves` is true when data
 * goes anywhere on its own, which the card shows in pink instead of cyan.
 */
export function privacyStatusLine(input: {
  sessions: number;
  audioBytes: number;
  record: ProcessingRecord | null;
  deviceWord: string;
}): { text: string; leaves: boolean } {
  const { sessions, audioBytes, record, deviceWord } = input;
  const held =
    sessions === 0
      ? 'Nothing is recorded yet.'
      : `${plural(sessions, 'meeting', 'meetings')}, ${audioBytes > 0 ? `${formatBytes(audioBytes)} of audio` : 'no audio kept'}, all on this ${deviceWord}.`;
  const leaves = record ? whatLeaves(record) : null;
  const tail = record ? (leaves ?? 'Nothing leaves it unless you send it.') : '';
  return { text: [held, tail].filter(Boolean).join(' '), leaves: leaves !== null };
}

/**
 * The line at the foot of Settings. The prototype's "Audio never leaves the phone. Cloud only
 * syncs the text." is shown only when it is true: transcription and the outcome model both run
 * on the device. "Cloud only syncs the text" is dropped while Skjald Cloud is off, since nothing
 * syncs then. Otherwise it says which text or audio goes where. Null until the record has been
 * read: no promise is made before it is known.
 */
export function settingsPromiseLine(record: ProcessingRecord | null, deviceWord: string, cloud: boolean): string | null {
  if (!record) return null;
  const leaves = whatLeaves(record);
  if (leaves) return leaves;
  return cloud
    ? `Audio stays on the ${deviceWord} unless cloud processing is on. Nothing else leaves it.`
    : `Audio never leaves the ${deviceWord}.`;
}

/**
 * "Delete everything": the phrase to type, and what to say afterwards. The core checks the
 * phrase too (privacy/wipe.rs `CONFIRM_PHRASE`); this only enables the button.
 */
export const DELETE_EVERYTHING_PHRASE = 'delete everything';

export function phraseMatches(typed: string): boolean {
  return typed.trim().toLowerCase() === DELETE_EVERYTHING_PHRASE;
}

/** What the first confirmation says will go, and what will not. */
export function deleteEverythingBody(deviceWord: string): string {
  return `Every meeting, recording, transcript, outcome, saved word, dictation and voice on this ${deviceWord} is deleted. Meetings on legal hold are kept. Settings, destinations and the receipts of removal requests stay. Anything already sent stays where it went. This cannot be undone.`;
}

/** What was done, from the report: what went, and what was kept or could not be removed. */
export function wipeSummary(report: WipeReport): string {
  const parts = [
    report.sessionsDeleted === 0
      ? 'There were no meetings to delete.'
      : `${plural(report.sessionsDeleted, 'meeting', 'meetings')} deleted with their recordings.`,
  ];
  const other = report.vocabularyDeleted + report.dictationsDeleted + report.voicesDeleted;
  if (other > 0) parts.push(`${plural(other, 'other record', 'other records')} deleted: saved words, dictations and voices.`);
  if (report.sessionsHeld > 0) {
    parts.push(`${plural(report.sessionsHeld, 'meeting', 'meetings')} on legal hold ${report.sessionsHeld === 1 ? 'was' : 'were'} kept.`);
  }
  if (report.foldersLeft > 0) {
    parts.push(
      `${plural(report.foldersLeft, 'folder', 'folders')} could not be emptied and ${report.foldersLeft === 1 ? 'is' : 'are'} still on disk.`,
    );
  }
  if (report.foldersNotFound > 0) {
    parts.push(
      `${plural(report.foldersNotFound, "meeting's folder", "meetings' folders")} could not be found on disk, so nothing was removed for ${report.foldersNotFound === 1 ? 'it' : 'them'}.`,
    );
  }
  if (report.orphanFoldersRemoved > 0) {
    parts.push(
      `${plural(report.orphanFoldersRemoved, 'leftover folder', 'leftover folders')} that no meeting pointed at ${report.orphanFoldersRemoved === 1 ? 'was' : 'were'} removed.`,
    );
  }
  return parts.join(' ');
}

/**
 * Privacy › Voices. Naming a voice keeps a voice print on this device, and later meetings use it to
 * recognise that person. It never leaves the device, "Remove a person" deletes the one it holds, and
 * "Forget all voice prints" deletes every one while the names and transcribed lines stay.
 */
export const VOICES = {
  title: 'Voices',
  remember: {
    title: 'Remember voices',
    on: (device: string) =>
      `Name a voice once and Skjald recognises it in later meetings. The voice print stays on this ${device}.`,
    off: 'New voices are not remembered. Each meeting names its speakers from scratch.',
  },
  forget: {
    title: 'Forget all voice prints',
    description: 'Names and what was said stay. Skjald stops recognising anyone until you name them again.',
    action: 'Forget',
    confirmTitle: 'Forget all voice prints?',
    confirmBody:
      'Skjald will no longer recognise anyone it has learned. Names on past meetings and every line stay as they are.',
    confirmLabel: 'Forget',
    done: (n: number) => (n === 0 ? 'There were no voice prints.' : n === 1 ? 'Forgot 1 voice print.' : `Forgot ${n} voice prints.`),
  },
} as const;
