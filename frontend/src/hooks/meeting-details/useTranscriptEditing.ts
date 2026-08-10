import { useCallback, useEffect, useState } from 'react';
import { Transcript } from '@/types';
import { toast } from 'sonner';
import { invoke as invokeTauri } from '@tauri-apps/api/core';
import { useAllTranscripts } from './useAllTranscripts';

interface TranscriptSegmentUpdate {
  id: string;
  text: string;
}

interface UseTranscriptEditingProps {
  meetingId: string;
  onRefetchTranscripts?: () => Promise<void>;
}

// Loads the full (non-paginated) transcript for editing, and persists text edits
// made to existing segments back to the database.
export function useTranscriptEditing({ meetingId, onRefetchTranscripts }: UseTranscriptEditingProps) {
  const { fetchAllTranscripts } = useAllTranscripts();
  const [transcripts, setTranscripts] = useState<Transcript[]>([]);
  const [isLoading, setIsLoading] = useState(true);
  const [isSaving, setIsSaving] = useState(false);

  useEffect(() => {
    let cancelled = false;

    const load = async () => {
      setIsLoading(true);
      const all = await fetchAllTranscripts(meetingId);
      if (!cancelled) {
        setTranscripts(all);
        setIsLoading(false);
      }
    };

    load();

    return () => {
      cancelled = true;
    };
  }, [meetingId, fetchAllTranscripts]);

  const handleSaveSegments = useCallback(async (updates: TranscriptSegmentUpdate[]) => {
    if (updates.length === 0) {
      return;
    }

    setIsSaving(true);
    try {
      await invokeTauri('api_update_transcript_segments', { updates });

      setTranscripts(prev => prev.map(t => {
        const update = updates.find(u => u.id === t.id);
        return update ? { ...t, text: update.text } : t;
      }));

      if (onRefetchTranscripts) {
        await onRefetchTranscripts();
      }
    } catch (error) {
      console.error('❌ Failed to save transcript edits:', error);
      toast.error('Failed to save transcript');
      throw error;
    } finally {
      setIsSaving(false);
    }
  }, [onRefetchTranscripts]);

  const handleRenameSpeaker = useCallback(async (speakerId: string, newName: string) => {
    const trimmed = newName.trim();
    if (!trimmed) {
      return;
    }

    try {
      // If the new name matches another speaker already in this meeting, the
      // backend merges into that speaker instead of renaming -- returning its
      // id/name rather than speakerId's, so every one of speakerId's segments
      // ends up correctly reassigned below either way.
      const result = await invokeTauri<{ speaker_id: string; display_name: string; merged: boolean }>(
        'api_rename_speaker',
        { speakerId, displayName: trimmed, meetingId }
      );

      setTranscripts(prev => prev.map(t =>
        t.speaker_id === speakerId ? { ...t, speaker_id: result.speaker_id, speaker_name: result.display_name } : t
      ));

      if (onRefetchTranscripts) {
        await onRefetchTranscripts();
      }
    } catch (error) {
      console.error('❌ Failed to rename speaker:', error);
      toast.error('Failed to rename speaker');
    }
  }, [meetingId, onRefetchTranscripts]);

  // Reassigns ONE segment to a speaker, identified by display name -- matching an
  // existing speaker already used in this meeting if one matches (case-insensitive),
  // or creating a brand-new speaker otherwise. Unlike handleRenameSpeaker, this never
  // renames an existing speaker or touches any other segment.
  const handleReassignSpeaker = useCallback(async (transcriptId: string, speakerName: string) => {
    const trimmed = speakerName.trim();
    if (!trimmed) {
      return;
    }

    try {
      const result = await invokeTauri<{ speaker_id: string; display_name: string }>(
        'api_reassign_transcript_speaker',
        { transcriptId, meetingId, speakerName: trimmed }
      );

      setTranscripts(prev => prev.map(t =>
        t.id === transcriptId ? { ...t, speaker_id: result.speaker_id, speaker_name: result.display_name } : t
      ));

      if (onRefetchTranscripts) {
        await onRefetchTranscripts();
      }
    } catch (error) {
      console.error('❌ Failed to reassign transcript speaker:', error);
      toast.error('Failed to reassign speaker');
      throw error;
    }
  }, [meetingId, onRefetchTranscripts]);

  return {
    transcripts,
    isLoading,
    isSaving,
    handleSaveSegments,
    handleRenameSpeaker,
    handleReassignSpeaker,
  };
}
