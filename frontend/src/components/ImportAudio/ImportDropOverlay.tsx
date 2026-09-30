import React from 'react';
import { Download } from 'lucide-react';
import { getAudioFormatsDotList } from '@/constants/audioFormats';

interface ImportDropOverlayProps {
  visible: boolean;
}

/**
 * The scrim shown while an audio file is dragged over the window (design handoff: scrim
 * 0.4 with a 6 px blur, a dashed bronze card at radius 24). It only paints; the drop itself
 * is handled by the window's drag-drop listener in the layout.
 */
export function ImportDropOverlay({ visible }: ImportDropOverlayProps) {
  if (!visible) return null;

  return (
    <div
      className="pointer-events-none fixed inset-0 z-[80] flex animate-fade items-center justify-center bg-ink/40 backdrop-blur-[6px] motion-reduce:animate-none [@media(prefers-reduced-transparency:reduce)]:[backdrop-filter:none] [html[data-reduce-transparency='true']_&]:[backdrop-filter:none]"
    >
      <div className="flex flex-col items-center gap-3 rounded-sheet border-2 border-dashed border-accent/75 bg-paper/90 px-[60px] py-11 shadow-[0_30px_80px_rgba(32,31,27,0.28)]">
        <Download aria-hidden className="h-[46px] w-[46px] text-accent" strokeWidth={1.6} />
        <p className="text-[21px] font-semibold tracking-[-0.02em] text-ink">Drop audio file to import</p>
        <p className="font-mono text-eyebrow uppercase tracking-[0.08em] text-ink-muted">{getAudioFormatsDotList()}</p>
      </div>
    </div>
  );
}
