import React from 'react';
import { deviceWordNow } from '@/hooks/usePlatform';

interface ImportDropOverlayProps {
  visible: boolean;
  /** Dismisses the overlay (the Close button). */
  onClose?: () => void;
}

/**
 * Drop-anywhere (design handoff v5): shown while an audio file is dragged over the
 * window. A glass sheet inset 16 px, radius 28, with a dashed cyan edge. It only
 * paints; the drop itself is handled by the window's drag-drop listener in the layout.
 */
export function ImportDropOverlay({ visible, onClose }: ImportDropOverlayProps) {
  if (!visible) return null;

  return (
    // blur(24px) as drawn (the glass blur, not the sheet's 40); it follows Reduce Transparency.
    <div className="glass-sheet pointer-events-none fixed inset-4 z-[80] flex animate-fade flex-col items-center justify-center gap-3.5 rounded-[28px] border-[1.5px] border-dashed border-cyan/50 [--sheet-blur:var(--glass-blur)] motion-reduce:animate-none">
      <p className="text-[2.5rem] font-bold tracking-[-0.04em] text-fg">Drop it anywhere.</p>
      <p className="max-w-[380px] text-center font-serif text-[1.0625rem] leading-[1.5] text-muted [text-wrap:pretty]">
        Any audio or video file. It is read here on this {deviceWordNow()} and written up.
      </p>
      <button
        type="button"
        onClick={onClose}
        className="glass pointer-events-auto mt-2 min-h-11 px-[18px] text-[0.875rem] font-semibold text-fg"
      >
        Close
      </button>
    </div>
  );
}
