import { invoke } from '@tauri-apps/api/core';
import { normaliseLanguageCode } from '@/lib/summary-languages';

export const SUMMARY_LANGUAGE_RECENTS_KEY = 'summaryLanguageRecents';
export const SUMMARY_LANGUAGE_DEFAULT_KEY = 'summaryLanguageDefault';
const SUMMARY_LANGUAGE_FALLBACK_PREFIX = 'summaryLanguageFallback';
const DETECTED_SUMMARY_LANGUAGE_FALLBACK_PREFIX = 'detectedSummaryLanguageFallback';

export type SummaryLanguageStorage = 'metadata' | 'local_fallback';

export interface MeetingSummaryLanguagePreference {
  language: string | null;
  storage: SummaryLanguageStorage;
}

type RawMeetingSummaryLanguagePreference =
  | MeetingSummaryLanguagePreference
  | string
  | null;

export type SummaryLanguageDetectionReason =
  | 'detected'
  | 'tie'
  | 'low_confidence'
  | 'unsupported'
  | 'empty';

export interface SummaryLanguageDetectionResult {
  language: string | null;
  reason: SummaryLanguageDetectionReason;
}

export function readPinnedSummaryLanguageDefault(): string | null {
  if (typeof window === 'undefined') return null;
  try {
    return normaliseLanguageCode(window.localStorage.getItem(SUMMARY_LANGUAGE_DEFAULT_KEY));
  } catch {
    return null;
  }
}

export function writePinnedSummaryLanguageDefault(value: string | null): void {
  if (typeof window === 'undefined') return;
  try {
    if (value) window.localStorage.setItem(SUMMARY_LANGUAGE_DEFAULT_KEY, value);
    else window.localStorage.removeItem(SUMMARY_LANGUAGE_DEFAULT_KEY);
  } catch {
    // Preference writes are non-critical; meeting-specific persistence happens separately.
  }
}

function fallbackKey(prefix: string, meetingId: string): string {
  return `${prefix}:${meetingId}`;
}

function readLanguageFallback(prefix: string, meetingId: string): string | null {
  if (typeof window === 'undefined') return null;
  try {
    return normaliseLanguageCode(
      window.localStorage.getItem(fallbackKey(prefix, meetingId))
    );
  } catch {
    return null;
  }
}

function writeLanguageFallback(
  prefix: string,
  meetingId: string,
  language: string | null
): boolean {
  if (typeof window === 'undefined') return false;
  try {
    const key = fallbackKey(prefix, meetingId);
    if (language) window.localStorage.setItem(key, language);
    else window.localStorage.removeItem(key);
    return true;
  } catch {
    return false;
  }
}

function normalisePreferenceResponse(
  raw: RawMeetingSummaryLanguagePreference
): MeetingSummaryLanguagePreference {
  if (raw && typeof raw === 'object' && 'storage' in raw) {
    return {
      language: normaliseLanguageCode(raw.language),
      storage: raw.storage === 'local_fallback' ? 'local_fallback' : 'metadata',
    };
  }

  return {
    language: normaliseLanguageCode(raw),
    storage: 'metadata',
  };
}

export async function readMeetingSummaryLanguage(
  meetingId: string
): Promise<MeetingSummaryLanguagePreference> {
  const response = normalisePreferenceResponse(
    await invoke<RawMeetingSummaryLanguagePreference>('api_get_meeting_summary_language', {
      meetingId,
    })
  );

  if (response.storage === 'local_fallback') {
    return {
      language: readLanguageFallback(SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId),
      storage: 'local_fallback',
    };
  }

  writeLanguageFallback(SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId, null);
  return response;
}

export async function saveMeetingSummaryLanguage(
  meetingId: string,
  language: string | null
): Promise<MeetingSummaryLanguagePreference> {
  const normalised = language ? normaliseLanguageCode(language) : null;
  const response = normalisePreferenceResponse(
    await invoke<RawMeetingSummaryLanguagePreference>('api_save_meeting_summary_language', {
      meetingId,
      summaryLanguage: normalised,
    })
  );

  if (response.storage === 'local_fallback') {
    if (!writeLanguageFallback(SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId, normalised)) {
      throw new Error('Failed to save summary language on this device');
    }
    return {
      language: normalised,
      storage: 'local_fallback',
    };
  }

  writeLanguageFallback(SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId, null);
  return {
    language: normaliseLanguageCode(response.language ?? normalised),
    storage: 'metadata',
  };
}

export async function applyPinnedSummaryLanguageToMeeting(meetingId: string): Promise<string | null> {
  const pinned = readPinnedSummaryLanguageDefault();
  if (!pinned) return null;

  await saveMeetingSummaryLanguage(meetingId, pinned);

  return pinned;
}

export async function readCachedDetectedSummaryLanguage(meetingId: string): Promise<string | null> {
  const response = normalisePreferenceResponse(
    await invoke<RawMeetingSummaryLanguagePreference>(
      'api_get_meeting_detected_summary_language',
      { meetingId }
    )
  );

  if (response.storage === 'local_fallback') {
    return readLanguageFallback(DETECTED_SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId);
  }

  writeLanguageFallback(DETECTED_SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId, null);
  return response.language;
}

export async function saveCachedDetectedSummaryLanguage(
  meetingId: string,
  language: string | null
): Promise<void> {
  const normalised = language ? normaliseLanguageCode(language) : null;
  const response = normalisePreferenceResponse(
    await invoke<RawMeetingSummaryLanguagePreference>(
      'api_save_meeting_detected_summary_language',
      {
        meetingId,
        detectedSummaryLanguage: normalised,
      }
    )
  );

  if (response.storage === 'local_fallback') {
    writeLanguageFallback(
      DETECTED_SUMMARY_LANGUAGE_FALLBACK_PREFIX,
      meetingId,
      normalised
    );
    return;
  }

  writeLanguageFallback(DETECTED_SUMMARY_LANGUAGE_FALLBACK_PREFIX, meetingId, null);
}

export async function detectTranscriptSummaryLanguage(
  transcriptTexts: string[]
): Promise<SummaryLanguageDetectionResult> {
  const detection = await invoke<SummaryLanguageDetectionResult>(
    'api_detect_transcript_summary_language',
    { transcriptTexts }
  );

  return {
    language: normaliseLanguageCode(detection.language),
    reason: detection.reason,
  };
}

/**
 * The language to write a meeting's outcome in: its own override (Session › More ›
 * Summary language), else the language detected from its transcript (cached per
 * meeting), else null to let the model follow the transcript.
 */
/**
 * The language the transcriber read the meeting in, when it was exactly one. Several codes means auto-detect
 * heard a mix (often noise read as other languages), which says nothing reliable about the meeting.
 */
export function singleTranscribedLanguage(transcribed: readonly string[] | undefined): string | null {
  if (!transcribed || transcribed.length !== 1) return null;
  return normaliseLanguageCode(transcribed[0]);
}

/**
 * Order: the person's choice for this meeting, then the language the transcriber used (if one), then the
 * cached detection, then detection from the transcript text.
 */
export async function resolveSummaryLanguage(
  meetingId: string,
  transcriptTexts: string[],
  transcribedLanguages?: readonly string[],
): Promise<string | null> {
  try {
    const perMeeting = await readMeetingSummaryLanguage(meetingId);
    if (perMeeting.language) return perMeeting.language;
  } catch (err) {
    console.warn('Failed to load meeting summary language:', err);
  }
  const transcribed = singleTranscribedLanguage(transcribedLanguages);
  if (transcribed) return transcribed;
  try {
    const cachedDetected = await readCachedDetectedSummaryLanguage(meetingId);
    if (cachedDetected) return cachedDetected;
  } catch (err) {
    console.warn('Failed to load cached detected summary language:', err);
  }
  if (transcriptTexts.length === 0) return null;
  try {
    return (await detectAndCacheSummaryLanguage(meetingId, transcriptTexts)).language;
  } catch (err) {
    console.warn('Failed to detect transcript summary language:', err);
    return null;
  }
}

export async function detectAndCacheSummaryLanguage(
  meetingId: string,
  transcriptTexts: string[]
): Promise<SummaryLanguageDetectionResult> {
  const detection = await detectTranscriptSummaryLanguage(transcriptTexts);

  if (detection.language) {
    try {
      await saveCachedDetectedSummaryLanguage(meetingId, detection.language);
    } catch (error) {
      console.warn('Failed to cache detected summary language:', error);
    }
  }

  return detection;
}
