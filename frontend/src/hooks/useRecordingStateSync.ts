import { useEffect, useState } from 'react';
import { useRecordingState } from '@/contexts/RecordingStateContext';

interface UseRecordingStateSyncReturn {
  isBackendRecording: boolean;
  isRecordingDisabled: boolean;
  setIsRecordingDisabled: (value: boolean) => void;
}

/**
 * Keep the page-local `isRecording` in step with the projection.
 *
 * Previously polled `is_recording` every 1 second — retired in T6 alongside
 * `RecordingStateContext.setStatus` (arch spec §6: no external booleans-as-
 * state, no setInterval polling). Reads the same authoritative projection
 * everyone else does, so a mid-`capturing` refresh restores UI state without
 * a poll loop.
 */
export function useRecordingStateSync(
  isRecording: boolean,
  setIsRecording: (value: boolean) => void,
  setIsMeetingActive: (value: boolean) => void,
): UseRecordingStateSyncReturn {
  const [isRecordingDisabled, setIsRecordingDisabled] = useState(false);
  const { isRecording: projectedRecording } = useRecordingState();

  useEffect(() => {
    if (projectedRecording && !isRecording) {
      setIsRecording(true);
      setIsMeetingActive(true);
    } else if (!projectedRecording && isRecording) {
      setIsRecording(false);
    }
  }, [projectedRecording, isRecording, setIsRecording, setIsMeetingActive]);

  return {
    isBackendRecording: projectedRecording,
    isRecordingDisabled,
    setIsRecordingDisabled,
  };
}
