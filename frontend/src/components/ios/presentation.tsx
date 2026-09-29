'use client';

import { createContext, useContext } from 'react';

/**
 * How the shared sheets present themselves. The iPhone shell shows bottom
 * sheets; the iPad/Mac shell (components/desk) sets 'dialog', and the same
 * sheets - tag picker, send, edit line, consent - become the prototype's
 * centred cards (design handoff §15: "Dialogs are centred cards 400-540 px
 * wide, radius 22-24").
 */
export type Presentation = 'sheet' | 'dialog';

const PresentationContext = createContext<Presentation>('sheet');

export const PresentationProvider = PresentationContext.Provider;

export function usePresentation(): Presentation {
  return useContext(PresentationContext);
}

/** The centred card's surface (iPad and Mac prototype dialogs). */
export const DIALOG_CARD =
  'relative max-w-[calc(100%-32px)] rounded-[22px] border-[0.5px] border-ink/[0.18] bg-surface/[0.94] p-[26px] shadow-[0_30px_80px_rgba(17,17,16,0.3),inset_0_1px_0_rgba(255,255,255,0.9)] backdrop-blur-[50px] backdrop-saturate-[1.8]';
