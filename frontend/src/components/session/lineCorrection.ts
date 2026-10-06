import type { SessionLine } from '@/services/sessionService';

/**
 * The rules behind "Correct a line": what a transcript row says about itself, the
 * wording of the dialog's uncertain box, and which backend calls a Save turns into.
 * Kept free of React so they can be tested on their own.
 */

/** The line as the dialog needs it. */
export interface EditTarget {
  lineId: string;
  t: number | null;
  speakerId: string | null;
  text: string;
  confidence: number | null;
  lowConfidence: boolean;
  uncertainWord: string | null;
}

/** What the dialog hands back on Save. */
export interface EditResult {
  text: string;
  speakerId: string | null;
  everyLineFromVoice: boolean;
  /** Set only when a suggestion was chosen: the "Add the choice to Vocabulary" switch. Otherwise the preference decides. */
  addToVocabulary: boolean | undefined;
}

export function editTargetFor(line: SessionLine): EditTarget {
  return {
    lineId: line.id,
    t: line.t,
    speakerId: line.speakerId,
    text: line.text,
    confidence: line.confidence,
    lowConfidence: line.lowConfidence,
    uncertainWord: line.uncertainWord,
  };
}

type Flags = Pick<SessionLine, 'edited' | 'lowConfidence'>;

/** A corrected line is never flagged again, whatever the engine thought of the original. */
export function isFlagged(line: Flags): boolean {
  return line.lowConfidence && !line.edited;
}

/** "edited", or "low confidence" for an uncorrected uncertain line; nothing otherwise. */
export function lineMarker(line: Flags): 'edited' | 'low confidence' | null {
  if (line.edited) return 'edited';
  return line.lowConfidence ? 'low confidence' : null;
}

/** "Mette · edited", "Mette · low confidence", or just the name. Empty when there is nothing to say. */
export function lineLabel(line: Flags & Pick<SessionLine, 'speakerName'>): string {
  return [line.speakerName, lineMarker(line)].filter(Boolean).join(' · ');
}

/** The row's action: "Check" for a line the engine was unsure of, "Edit" for the rest. */
export function lineAction(line: Flags): 'Check' | 'Edit' {
  return isFlagged(line) ? 'Check' : 'Edit';
}

/** "Low confidence · 41%"; without a score, just "Low confidence". */
export function confidenceLabel(confidence: number | null): string {
  if (confidence === null || !Number.isFinite(confidence)) return 'Low confidence';
  return `Low confidence · ${Math.round(Math.min(1, Math.max(0, confidence)) * 100)}%`;
}

/**
 * The sentence in the dialog's uncertain box. The question is only asked when there is
 * something to choose from, and "It heard" only when the engine said what it heard.
 * After a choice it says only what is true of a save: this line is corrected. It does
 * not claim the correction reaches other lines - a save changes this line's text.
 */
export function uncertainNote({
  confidence,
  heard,
  hasOptions,
  picked,
}: {
  confidence: number | null;
  heard: string | null;
  hasOptions: boolean;
  picked: boolean;
}): string {
  if (picked) return 'Corrected by you.';
  const parts = [`${confidenceLabel(confidence)}.`];
  if (heard) parts.push(`It heard “${heard}”.`);
  if (hasOptions) parts.push('Did it mean one of these?');
  return parts.join(' ');
}

const WORD_CHAR = /[\p{L}\p{N}]/u;

function isWordAt(text: string, index: number): boolean {
  return index >= 0 && index < text.length && WORD_CHAR.test(text[index]);
}

/** The index of `word` in `text` as a whole word (not inside another), preferring an exact-case match. */
function findWord(text: string, word: string): number {
  for (const [haystack, needle] of [
    [text, word],
    [text.toLowerCase(), word.toLowerCase()],
  ]) {
    if (needle.length !== word.length || haystack.length !== text.length) continue;
    let from = 0;
    for (;;) {
      const at = haystack.indexOf(needle, from);
      if (at < 0) break;
      if (!isWordAt(text, at - 1) && !isWordAt(text, at + word.length)) return at;
      from = at + 1;
    }
  }
  return -1;
}

/**
 * Puts the chosen suggestion where the uncertain word stands. `replacing` lists what may be
 * there, most recent first (the earlier choice, then what was heard); the first one found is
 * replaced. Text that holds none of them is returned unchanged - the person has rewritten it.
 */
export function applyChoice(text: string, replacing: readonly (string | null)[], choice: string): string {
  for (const word of replacing) {
    if (!word) continue;
    const at = findWord(text, word);
    if (at >= 0) return text.slice(0, at) + choice + text.slice(at + word.length);
  }
  return text;
}

export interface CorrectionPlan {
  /** "Every line from this voice": rename this voice, in this session's voices. */
  renameVoice: { speakerId: string; name: string } | null;
  /** The single-line overlay, or null when nothing on the line changes. */
  edit: { text: string | null; speakerId: string | null; addToVocabulary: boolean | undefined } | null;
}

/**
 * What a Save does. Renaming the voice replaces the per-line speaker override; the text, if it
 * changed, is still its own overlay. `addToVocabulary` travels only with a text change.
 */
export function planCorrection(
  original: { text: string; speakerId: string | null },
  result: EditResult,
  speakers: readonly { id: string; name: string }[],
): CorrectionPlan {
  const text = result.text.trim();
  const textChanged = text !== '' && text !== original.text.trim();
  const speakerChanged = result.speakerId !== null && result.speakerId !== original.speakerId;
  const addToVocabulary = textChanged ? result.addToVocabulary : undefined;

  if (speakerChanged && result.everyLineFromVoice && original.speakerId) {
    const name = speakers.find((s) => s.id === result.speakerId)?.name;
    return {
      renameVoice: name ? { speakerId: original.speakerId, name } : null,
      edit: textChanged ? { text, speakerId: null, addToVocabulary } : null,
    };
  }
  if (speakerChanged || textChanged) {
    return {
      renameVoice: null,
      edit: {
        text: textChanged ? text : null,
        speakerId: speakerChanged ? result.speakerId : null,
        addToVocabulary,
      },
    };
  }
  return { renameVoice: null, edit: null };
}

export interface AssignPlan {
  /** Merge the voice into the named speaker, in every line it spoke. */
  renameVoice: { speakerId: string; name: string } | null;
  /** Give only this line to the speaker. */
  editLine: { lineId: string; speakerId: string } | null;
}

/**
 * Giving a line (or its whole voice) to a speaker already in the meeting, from the transcript's
 * "Who is this?". Every line merges the voice into the speaker by name; otherwise only the line moves.
 */
export function planAssign(
  voiceId: string,
  lineId: string,
  other: { id: string; name: string },
  everyLine: boolean,
): AssignPlan {
  if (other.id === voiceId) return { renameVoice: null, editLine: null };
  return everyLine
    ? { renameVoice: { speakerId: voiceId, name: other.name }, editLine: null }
    : { renameVoice: null, editLine: { lineId, speakerId: other.id } };
}
