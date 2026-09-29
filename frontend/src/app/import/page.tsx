'use client';

import { Suspense } from 'react';
import { useSearchParams } from 'next/navigation';
import { IosImportScreen } from '@/components/ios/settings/IosImportScreen';

function ImportPage() {
  return <IosImportScreen preselectedPath={useSearchParams().get('path')} />;
}

/** Import audio (iPhone page). Query: optional `?path=` for a file handed over. */
export default function Page() {
  return (
    <Suspense fallback={null}>
      <ImportPage />
    </Suspense>
  );
}
