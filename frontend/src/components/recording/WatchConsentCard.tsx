'use client';

import { useEffect, useState } from 'react';
import { addParticipant, toggleParticipant } from '@/lib/consentFlow';
import { consentTally, everyoneAgreed } from '@/lib/watch';
import { useWatchConsentRequests } from '@/hooks/useWatchConsentRequests';
import type { ConsentParticipant } from '@/lib/recordingSession';

/**
 * The participant card for a recording started on the Apple Watch under strict rules (design
 * v5.1, "Announce from the wrist"): the watch asks, the phone shows who is in the room, each person
 * taps their name, and the watch shows "n of m agreed" and enables Start once everyone has.
 * Nothing is recorded here; it only answers the watch.
 */
export function WatchConsentCard() {
  const { requestId, report, dismiss } = useWatchConsentRequests();
  const [people, setPeople] = useState<ConsentParticipant[]>([]);
  const [draft, setDraft] = useState('');

  useEffect(() => {
    if (requestId) {
      setPeople([]);
      setDraft('');
    }
  }, [requestId]);

  // The watch hears every change, including the first empty card.
  useEffect(() => {
    if (requestId) report(people);
  }, [requestId, people, report]);

  if (!requestId) return null;
  const tally = consentTally(people);
  const done = everyoneAgreed(people);

  const add = () => {
    setPeople((current) => addParticipant(current, draft));
    setDraft('');
  };

  return (
    <div role="dialog" aria-modal="true" aria-label="Everyone must agree" className="fixed inset-0 z-50 flex items-end justify-center bg-scrim md:items-center">
      <div className="glass-sheet w-full max-w-[420px] rounded-t-[30px] px-7 pb-10 pt-6 md:rounded-[22px]">
        <div className="font-mono text-eyebrow uppercase text-dim">From your watch</div>
        <h2 className="mt-2 text-[1.5rem] font-bold tracking-[-0.02em] text-fg">Everyone must agree</h2>
        <p className="mt-2 font-serif text-[1.0625rem] leading-[1.5] text-muted">
          Each person taps their name. The watch starts when everyone has agreed.
        </p>
        <div className="mt-4 flex flex-wrap gap-2">
          {people.map((p) => (
            <button
              key={p.name}
              type="button"
              aria-pressed={p.agreed}
              onClick={() => setPeople((current) => toggleParticipant(current, p.name))}
              className={`min-h-11 rounded-full border px-4 text-[0.9375rem] font-semibold ${
                p.agreed ? 'border-pink bg-pink/15 text-pink' : 'border-border text-fg'
              }`}
            >
              {p.name}
            </button>
          ))}
        </div>
        <div className="mt-3 flex gap-2">
          <input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onKeyDown={(e) => e.key === 'Enter' && add()}
            placeholder="Add someone"
            aria-label="Add someone in the room"
            className="glass min-h-11 min-w-0 flex-1 !rounded-[14px] px-3.5 text-[1rem] text-fg"
          />
          <button type="button" onClick={add} className="glass min-h-11 px-4 text-[0.875rem] font-semibold text-cyan">
            Add
          </button>
        </div>
        <div className="mt-4 flex items-center justify-between">
          <span role="status" className="font-mono text-meta uppercase text-dim">
            {tally ? `${tally.agreed} of ${tally.total} agreed` : 'Nobody added yet'}
          </span>
          <button
            type="button"
            onClick={dismiss}
            className={`press min-h-11 rounded-full px-5 text-[0.875rem] font-semibold ${
              done ? 'bg-sunset-deep text-on-sunset' : 'border border-border text-fg'
            }`}
          >
            {done ? 'Done' : 'Close'}
          </button>
        </div>
      </div>
    </div>
  );
}
