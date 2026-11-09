'use client';

import { useRouter } from 'next/navigation';
import { AskBar } from '@/components/session/AskBar';
import { useIsIOSPhone } from '@/hooks/usePlatform';

/** Ask across every kept session (the Ask Shortcut / Spotlight action). The answer's citations open the line in its own session. */
export default function Page() {
  const router = useRouter();
  const phone = useIsIOSPhone();
  return (
    <div className="relative flex h-screen flex-col bg-page">
      <div className="px-5 pt-8">
        <h1 className="font-serif text-[1.75rem] leading-tight text-fg">Ask</h1>
        <p className="mt-1.5 text-[0.9062rem] leading-[1.5] text-lede">Across everything you have kept.</p>
      </div>
      <AskBar
        meetingId={null}
        desk={!phone}
        onOpenCitation={(c) =>
          router.push(
            `/meeting-details?id=${encodeURIComponent(c.meetingId)}&tab=transcript&line=${encodeURIComponent(c.lineId)}`,
          )
        }
      />
    </div>
  );
}
