import React from 'react';
import { getAudioFormatsDotList } from '@/constants/audioFormats';
import { deviceWordNow } from '@/hooks/usePlatform';

interface ImportDropOverlayProps {
  visible: boolean;
}

/**
 * Drop-anywhere (design handoff v5): shown while an audio file is dragged over the
 * window. A glass sheet inset 16 px, radius 28, with a dashed cyan edge. It only
 * paints; the drop itself is handled by the window's drag-drop listener in the layout.
 */
export function ImportDropOverlay({ visible }: ImportDropOverlayProps) {
  if (!visible) return null;

  return (
    <div className="glass-sheet pointer-events-none fixed inset-4 z-[80] flex animate-fade flex-col items-center justify-center gap-3.5 rounded-[28px] border-[1.5px] border-dashed border-cyan/50 motion-reduce:animate-none">
      <p className="text-[40px] font-bold tracking-[-0.04em] text-fg">Drop it anywhere.</p>
      <p className="max-w-[380px] text-center font-serif text-[17px] leading-[1.5] text-ink-muted [text-wrap:pretty]">
        Any audio file. It is read here on this {deviceWordNow()} and written up.
      </p>
      <p className="font-mono text-eyebrow uppercase tracking-[0.08em] text-dim">{getAudioFormatsDotList()}</p>
    </div>
  );
}
