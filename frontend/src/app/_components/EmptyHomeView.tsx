'use client';

import { useIosHome } from '@/components/ios/home/IosHomeContext';
import { EmptyHome } from '@/components/shared/EmptyHome';

/**
 * iPad/Mac detail pane before anything is recorded (the iPhone shows the same line on
 * Home). Record and Import sit at the sidebar's foot.
 */
export function EmptyHomeView() {
  const { download } = useIosHome();
  return <EmptyHome download={download} centered />;
}
