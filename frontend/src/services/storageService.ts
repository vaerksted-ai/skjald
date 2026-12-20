/**
 * Storage Service
 *
 * Handles all meeting storage and retrieval Tauri backend calls (SQLite persistence).
 * Pure 1-to-1 wrapper - no error handling changes, exact same behavior as direct invoke calls.
 */

import { invoke } from '@tauri-apps/api/core';
import { Transcript } from '@/types';

export interface SaveMeetingRequest {
  meetingTitle: string;
  transcripts: Transcript[];
  folderPath: string | null;
  platform: string | null;
  startedAt: string | null;
  endedAt: string | null;
}

export interface SaveMeetingResponse {
  meeting_id: string;
  /** pending | running | completed | failed | unavailable -- see api_save_transcript. */
  diarization_status?: string;
}

export interface Meeting {
  id: string;
  title: string;
  [key: string]: any; // Allow additional properties from backend
}

/**
 * Storage Service
 * Singleton service for managing meeting storage operations
 */
export class StorageService {
  /**
   * Save meeting transcript to SQLite database
   * @param meetingTitle - Title of the meeting
   * @param transcripts - Array of transcript segments
   * @param folderPath - Optional folder path for audio file
   * @param platform - Detected online-meeting platform (e.g. "zoom"), or null for a local/manual recording
   * @param startedAt - Real recording start time (RFC3339), or null if unavailable
   * @param endedAt - Real recording end time (RFC3339), or null if unavailable
   * @param summaryLanguage - The resolved summary language for this take (pinned default, else detected), or null
   * @param expectedSpeakerCount - How many people the person said were in the room, or null for auto
   * @returns Promise with { meeting_id: string }
   */
  async saveMeeting(
    meetingTitle: string,
    transcripts: Transcript[],
    folderPath: string | null,
    platform: string | null = null,
    startedAt: string | null = null,
    endedAt: string | null = null,
    summaryLanguage: string | null = null,
    expectedSpeakerCount: number | null = null
  ): Promise<SaveMeetingResponse> {
    return invoke<SaveMeetingResponse>('api_save_transcript', {
      meetingTitle,
      transcripts,
      folderPath,
      platform,
      startedAt,
      endedAt,
      // The outcome's language, so a cloud run (which has no webview in the loop) writes in it. Null: follow the transcript.
      summaryLanguage,
      // The person's count, used as the split's ceiling on the Mac and the cap in the cloud. Null: work it out.
      expectedSpeakerCount,
    });
  }

  /**
   * Get meeting details by ID
   * @param meetingId - ID of the meeting to fetch
   * @returns Promise with meeting details
   */
  async getMeeting(meetingId: string): Promise<Meeting> {
    return invoke<Meeting>('api_get_meeting', { meetingId });
  }

  /**
   * Get list of all meetings
   * @returns Promise with array of meetings
   */
  async getMeetings(): Promise<Meeting[]> {
    return invoke<Meeting[]>('api_get_meetings');
  }
}

// Export singleton instance
export const storageService = new StorageService();
