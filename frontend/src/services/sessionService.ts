import { invoke } from '@tauri-apps/api/core';
import type { TimelineSession } from '@/lib/timeline';
import type { ConsentRecord, Gap, TypedNote } from '@/lib/recordingSession';
import { resolveSummaryLanguage } from '@/lib/summary-language-preferences';

export interface Tag {
  name: string;
  created_at: string;
}

export interface OutcomeItem {
  t: number | null;
  text: string;
  /** Who a to-do is for, when the write-up named one. Absent on decisions and on older outcomes. */
  owner?: string | null;
}

/** One line of a session's transcript (`api_get_session`), corrections applied. */
export interface SessionLine {
  id: string;
  t: number | null;
  end: number | null;
  speakerId: string | null;
  speakerName: string | null;
  text: string;
  edited: boolean;
  /** 0 to 1. Null when the engine gave none (Parakeet, and sessions from before it was kept). */
  confidence: number | null;
  /** True only when the engine was unsure and the line has not been corrected. Never true on a null confidence. */
  lowConfidence: boolean;
  /** The word the engine was least sure of, when it is known. */
  uncertainWord: string | null;
}

/** `api_line_suggestions`: what the engine heard and up to three alternatives. Either may be missing. */
export interface LineSuggestions {
  heard: string | null;
  options: string[];
}

/** A calendar event whose time fits a recording that was not started from it. */
export interface CalendarLinkSuggestion {
  id: string;
  source: 'apple' | 'google' | 'microsoft';
  title: string;
  start: string;
  end: string;
  /** The other attendees' names (the person themself is not in it). */
  attendees: string[];
}

export interface SessionView {
  id: string;
  title: string;
  startedAt: string;
  duration: number | null;
  languages: string[];
  tag: string | null;
  ruleDestination: string | null;
  sendTarget: { id: string; name: string } | null;
  outcome: {
    status: 'completed' | 'pending' | 'failed' | 'cancelled' | 'none' | string;
    summary: string;
    /** The summary as topic groups with stamped bullets; empty when the write-up is a paragraph. */
    sections?: { heading: string | null; items: OutcomeItem[] }[];
    decisions: OutcomeItem[];
    actions: OutcomeItem[];
    error: string | null;
  };
  extras: { consent: ConsentRecord | null; markers: { t: number }[]; gaps: Gap[]; notes: TypedNote[] };
  /** The calendar event this was recorded for, when it was started from one. Nothing is written back to it yet.
   * `attendees` are the other people on the invite (not the person themself), kept on this device. */
  calendarEvent: { id: string; source: 'apple' | 'google' | 'microsoft'; attendees: string[] } | null;
  lines: SessionLine[];
  speakers: { id: string; name: string }[];
  audioPath: string | null;
  audioBytes: number | null;
  folderPath: string | null;
  diarizationRunning: boolean;
}

export interface Destination {
  id: string;
  name: string;
  url: string;
  send_transcript: boolean;
  send_consent: boolean;
  auto_tag: string | null;
  enabled: boolean;
  last_result: {
    ok: boolean;
    status: string;
    response_status_code: number | null;
    last_error: string | null;
    attempt_count: number;
    max_attempts: number;
    at: string;
  } | null;
}

export interface Delivery {
  id: string;
  webhook_id: string;
  event_type: string;
  status: 'pending' | 'success' | 'failed' | string;
  attempt_count: number;
  max_attempts: number;
  last_error: string | null;
  response_status_code: number | null;
  updated_at: string;
  delivered_at: string | null;
  meeting_id: string | null;
}

/** One voice in a session (`api_get_session_voices`), most talk first. `share` is 0-1 of the session's talk time. */
export interface SessionVoice {
  id: string;
  name: string;
  named: boolean;
  lines: number;
  share: number;
  sessions: number;
}

export type RetentionPeriod = '7d' | '30d' | '90d' | 'keep';

/** What `api_get_retention` reports of the user's keep-and-delete schedule. */
export interface RetentionSchedule {
  audio: RetentionPeriod;
  text: RetentionPeriod;
  deleteAudioAfterOutcome: boolean;
}

/** A transcript line an answer rests on. `t` is seconds into that session's recording. */
export interface AskCitation {
  meetingId: string;
  meetingTitle: string;
  lineId: string;
  t: number;
  text: string;
}

/** `api_ask`: `found: false` means the sessions do not contain the answer, and `answer` says so. */
export interface AskAnswer {
  found: boolean;
  answer: string;
  citations: AskCitation[];
}

interface AttendeeSuggestions {
  attendees: { name: string; email: string }[];
}

/** Skjald v2 session commands (frontend/src-tauri/src/api/session_commands.rs, webhooks/commands.rs). */
export const sessionService = {
  getTimeline: () => invoke<TimelineSession[]>('api_get_timeline'),
  getSession: (meetingId: string) => invoke<SessionView>('api_get_session', { meetingId }),
  listTags: () => invoke<Tag[]>('api_list_tags'),
  setMeetingTag: (meetingId: string, tag: string | null) =>
    invoke<Tag | null>('api_set_meeting_tag', { meetingId, tag }),
  markOpened: (meetingId: string) => invoke<void>('api_mark_meeting_opened', { meetingId }),
  deleteMeeting: (meetingId: string) => invoke('api_delete_meeting', { meetingId }),
  renameMeeting: (meetingId: string, title: string) => invoke('api_save_meeting_title', { meetingId, title }),
  /** Writes (or rewrites) the outcome in the meeting's summary language. */
  writeOutcome: async (meetingId: string) => {
    let summaryLanguage: string | null = null;
    try {
      const session = await invoke<SessionView>('api_get_session', { meetingId });
      summaryLanguage = await resolveSummaryLanguage(
        meetingId,
        session.lines.map((l) => l.text),
        session.languages,
      );
    } catch (err) {
      console.warn('Summary language unavailable; the model follows the transcript:', err);
    }
    return invoke('api_write_outcome', { meetingId, summaryLanguage });
  },
  addNote: (meetingId: string, text: string) => invoke<TypedNote>('api_add_session_note', { meetingId, text }),
  /**
   * A single-line correction (overlay). `speakerId` overrides only this line. `addToVocabulary`
   * true or false overrides the "learn corrected words" preference for this correction; leave it
   * out to follow the preference.
   */
  editLine: (
    meetingId: string,
    lineId: string,
    text: string | null,
    speakerId: string | null,
    addToVocabulary?: boolean,
  ) => invoke('api_edit_transcript_line', { meetingId, lineId, text, speakerId, addToVocabulary }),
  /** Alternatives for a low-confidence line: what was heard, and 0 to 3 words it may have meant. */
  lineSuggestions: (meetingId: string, lineId: string) =>
    invoke<LineSuggestions>('api_line_suggestions', { meetingId, lineId }),
  /** "Every line from this voice": renames the voice (merging into a same-named speaker). */
  renameSpeaker: (meetingId: string, speakerId: string, displayName: string) =>
    invoke('api_rename_speaker', { meetingId, speakerId, displayName }),
  getVoices: (meetingId: string) => invoke<SessionVoice[]>('api_get_session_voices', { meetingId }),
  /** Names a voice in every session it appears in; an empty name clears it. Resolves to the stored name. */
  nameVoice: (speakerId: string, name: string) => invoke<string>('api_name_voice', { speakerId, name }),
  /** The full name on this computer's account, to offer as the person's own name. Null when unknown. */
  systemUserName: () => invoke<string | null>('api_system_user_name').catch(() => null),
  /** Every named or unnamed voice across sessions (the saved people), most talk first. */
  listVoices: () => invoke<SessionVoice[]>('api_list_voices'),
  /** "This is a person I have already saved": every line of `speakerId` here goes to the saved voice, and their voice print learns from it. */
  assignKnownVoice: (meetingId: string, speakerId: string, knownSpeakerId: string) =>
    invoke<void>('api_assign_known_voice', { meetingId, speakerId, knownSpeakerId }),
  /** Whether any line of this meeting is already the person's own "Me". */
  meetingHasMe: (meetingId: string) => invoke<boolean>('api_meeting_has_me', { meetingId }),
  /** "This voice is me": every line of `speakerId` here goes to "Me", and the voice print learns from it. */
  claimVoiceAsMe: (meetingId: string, speakerId: string) => invoke<void>('api_claim_voice_as_me', { meetingId, speakerId }),
  /** Gives one line to the speaker called `name` in this meeting (made if there is none). Nothing else changes. */
  reassignLine: (meetingId: string, lineId: string, name: string) =>
    invoke('api_reassign_transcript_speaker', { transcriptId: lineId, meetingId, speakerName: name }),
  /** The calendar event that fits when this was recorded (Apple, Google, Outlook), for "Was this …?". Null when none. */
  suggestCalendarLink: (meetingId: string) =>
    invoke<CalendarLinkSuggestion | null>('api_suggest_calendar_link', { meetingId }),
  /** Every calendar event near when this was recorded, for choosing one by hand. */
  calendarEventsAround: (meetingId: string) => invoke<CalendarLinkSuggestion[]>('api_calendar_events_around', { meetingId }),
  /** Looks for who spoke again with the speakers' count the person gave (or the invite's). */
  findSpeakers: (meetingId: string) => invoke<void>('api_set_expected_speakers', { meetingId, count: null }),
  linkCalendarEvent: (meetingId: string, suggestion: CalendarLinkSuggestion) =>
    invoke<void>('api_link_calendar_event', {
      meetingId,
      id: suggestion.id,
      source: suggestion.source,
      attendees: suggestion.attendees,
    }),
  /** First names of this session's calendar invite (Google and Microsoft), for "Name Mette". */
  attendeeGuesses: async (meetingId: string): Promise<string[]> => {
    const settled = await Promise.allSettled([
      invoke<AttendeeSuggestions | null>('api_get_calendar_attendee_suggestions', { meetingId }),
      invoke<AttendeeSuggestions | null>('api_get_microsoft_calendar_attendee_suggestions', { meetingId }),
    ]);
    const names = settled
      .flatMap((r) => (r.status === 'fulfilled' && r.value ? r.value.attendees : []))
      .map((a) => (a.name || a.email.split('@')[0]).split(' ')[0])
      .filter(Boolean);
    return Array.from(new Set(names));
  },
  getRetention: async () => (await invoke<{ settings: RetentionSchedule }>('api_get_retention')).settings,
  /** Answers from one session, or from every kept session when `meetingId` is null. Rejects with a plain message. */
  ask: (meetingId: string | null, question: string, language?: string) =>
    invoke<AskAnswer>('api_ask', { meetingId, question, language }),
  listDestinations: () => invoke<Destination[]>('api_list_destinations'),
  /** Resolves after the first attempt (or ~15 s). */
  sendOutcome: (meetingId: string, webhookId: string) => invoke<Delivery>('api_send_outcome', { meetingId, webhookId }),
  listSends: (meetingId: string) => invoke<Delivery[]>('api_list_meeting_sends', { meetingId }),
  retryDelivery: (deliveryId: string) => invoke<boolean>('api_retry_webhook_delivery', { deliveryId }),
};
