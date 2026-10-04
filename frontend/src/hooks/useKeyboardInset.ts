import { useEffect, useState } from 'react';

/**
 * Height in px of whatever covers the bottom of the layout viewport, i.e. the
 * on-screen keyboard. iOS WKWebView does not resize the layout viewport for the
 * keyboard, so a centred dialog ends up behind it; only `visualViewport` shrinks.
 * Pass `active` so the listeners exist only while a dialog is open.
 */
export function useKeyboardInset(active: boolean): number {
  const [inset, setInset] = useState(0);
  useEffect(() => {
    const vv = typeof window !== 'undefined' ? window.visualViewport : null;
    if (!active || !vv) {
      setInset(0);
      return;
    }
    const update = () => setInset(Math.max(0, Math.round(window.innerHeight - vv.height - vv.offsetTop)));
    update();
    vv.addEventListener('resize', update);
    vv.addEventListener('scroll', update);
    return () => {
      vv.removeEventListener('resize', update);
      vv.removeEventListener('scroll', update);
    };
  }, [active]);
  return inset;
}
