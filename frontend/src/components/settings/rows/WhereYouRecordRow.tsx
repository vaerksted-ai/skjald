'use client';

import { useEffect, useState } from 'react';
import { toast } from 'sonner';
import { useRecordingState } from '@/contexts/RecordingStateContext';
import { WHERE_YOU_RECORD_OPTIONS, whereYouRecordDescription } from '@/lib/recordingSettings';
import { consentService, type ConsentSettings } from '@/services/consentService';
import { ChipsRow } from '../rows';

/**
 * "Where you record" (prototype `recording`): the country whose rule applies, which sets what
 * the announcement says and, in Germany, that everyone must agree before anything is kept.
 * The core owns the rule (consent.rs); `consentService.setRegion` stores the choice and puts
 * the settings it answers with into the recording session, so the next recording uses them.
 * Locked while recording: the running take was started under the old rule.
 */
export function WhereYouRecordRow() {
  const { isRecording } = useRecordingState();
  const [settings, setSettings] = useState<ConsentSettings | null>(null);
  // The chip the user just pressed, until the core has answered.
  const [pending, setPending] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    consentService.getSettings().then((current) => {
      if (!cancelled) setSettings(current);
    });
    return () => {
      cancelled = true;
    };
  }, []);

  const choose = async (region: string) => {
    setPending(region);
    try {
      setSettings(await consentService.setRegion(region));
    } catch (error) {
      console.error('Failed to save where you record:', error);
      toast.error('Could not save where you record', {
        description: error instanceof Error ? error.message : String(error),
      });
    } finally {
      setPending(null);
    }
  };

  return (
    <ChipsRow
      title="Where you record"
      description={settings ? whereYouRecordDescription(settings) : undefined}
      options={WHERE_YOU_RECORD_OPTIONS}
      // Controlled even when the country is none of the three (a detected one): no chip is on.
      value={pending ?? settings?.region ?? ''}
      onValueChange={(region) => void choose(region)}
      disabled={isRecording}
    />
  );
}
