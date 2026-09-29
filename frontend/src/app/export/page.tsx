'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { IosExportScreen } from '@/components/ios/settings/IosExportScreen';

function ExportPage() {
  const meetingId = useSearchParams().get('id');
  return meetingId ? <IosExportScreen meetingId={meetingId} /> : null;
}

/** Export a session as a file. Query: `?id=<meeting>`. */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <ExportPage />
    </Suspense>
  );
}
