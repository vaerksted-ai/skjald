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
      toast.success('Transcript saved');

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
      await invokeTauri('api_rename_speaker', { speakerId, displayName: trimmed, meetingId });

      setTranscripts(prev => prev.map(t =>
        t.speaker_id === speakerId ? { ...t, speaker_name: trimmed } : t
      ));

      if (onRefetchTranscripts) {
        await onRefetchTranscripts();
      }
    } catch (error) {
      console.error('❌ Failed to rename speaker:', error);
      toast.error('Failed to rename speaker');
    }
  }, [meetingId, onRefetchTranscripts]);

  return {
    transcripts,
    isLoading,
    isSaving,
    handleSaveSegments,
    handleRenameSpeaker,
  };
}
