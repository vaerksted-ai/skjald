'use client';

import { useEffect, useMemo, useState } from 'react';
import { toast } from 'sonner';
import type { TimelineSession } from '@/lib/timeline';
import { sessionService } from '@/services/sessionService';
import { privacyService, type AuditEvent, type ProcessingRecord } from '@/services/privacyService';
import { SettingsCard, SettingsRow, ValueRow } from '../rows';
import { OptionDialog } from '../OptionDialog';
import { usePlan } from '../plan/PlanProvider';
import { auditSentence, auditTime, processingRecordRows, sessionOptionNote, usesCloudWords } from '../privacy';

/**
 * Settings > Privacy & data > Processing record (design rows in the prototype's `record`). The
 * top card is what a record of processing asks for, written from what this device really does
 * (`api_get_processing_record`): the transcription and outcome models, the retention schedule,
 * every destination that can receive a session. The card below it is the audit trail of one
 * session (`api_get_audit_trail`), newest session first; it holds facts about what happened,
 * never what was said.
 */
export function ProcessingRecordPage() {
  const { plan } = usePlan();

  const [record, setRecord] = useState<ProcessingRecord | null>(null);
  const [sessions, setSessions] = useState<TimelineSession[] | null>(null);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [events, setEvents] = useState<AuditEvent[] | null>(null);
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    privacyService.getProcessingRecord().then(setRecord).catch(() => toast.error('Could not read the processing record.'));
    sessionService
      .getTimeline()
      .then((list) => {
        const newestFirst = [...list].sort((a, b) => new Date(b.startedAt).getTime() - new Date(a.startedAt).getTime());
        setSessions(newestFirst);
        setSessionId(newestFirst[0]?.id ?? null);
      })
      .catch(() => setSessions([]));
  }, []);

  useEffect(() => {
    if (!sessionId) return;
    let stale = false;
    setEvents(null);
    privacyService
      .getAuditTrail(sessionId)
      .then((trail) => {
        if (!stale) setEvents(trail);
      })
      .catch(() => {
        if (!stale) toast.error('Could not read the audit trail.');
      });
    return () => {
      stale = true;
    };
  }, [sessionId]);

  const rows = useMemo(
    () => (record ? processingRecordRows(record, usesCloudWords(plan)) : []),
    [record, plan],
  );
  const session = sessions?.find((s) => s.id === sessionId) ?? null;

  return (
    <>
      {record && (
        <SettingsCard
          title="Processing record"
          description="The facts a record of processing asks for, filled in for you as the controller."
        >
          {rows.map((row) => (
            <SettingsRow key={row.title} title={row.title} description={row.description} />
          ))}
        </SettingsCard>
      )}

      {sessions && sessions.length > 0 && (
        <SettingsCard title={session ? `Audit trail · ${session.title}` : 'Audit trail'}>
          <ValueRow title="Session" value={session?.title} onPress={() => setPicking(true)} />
          {events?.map((event, index) => (
            <SettingsRow
              key={`${event.at}-${event.kind}-${index}`}
              title={auditSentence(event)}
              control={
                <span className="shrink-0 pt-px font-mono text-[0.75rem] text-ink-muted">
                  {auditTime(event.at, events[0].at)}
                </span>
              }
            />
          ))}
        </SettingsCard>
      )}

      <OptionDialog
        open={picking}
        onOpenChange={setPicking}
        title="Audit trail for"
        options={(sessions ?? []).map((s) => ({ value: s.id, label: s.title, note: sessionOptionNote(s.startedAt) }))}
        selected={sessionId ? [sessionId] : []}
        onChange={setSessionId}
      />
    </>
  );
}
