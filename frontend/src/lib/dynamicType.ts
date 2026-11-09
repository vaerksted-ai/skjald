// Dynamic Type for the webview UI.
//
// Every font size is in rem (Tailwind `text-[0.875rem]`, the named sizes in tailwind.config.js),
// so one number scales all text: the root font-size. On iPhone and iPad that number follows the
// iOS text-size setting. WebKit resolves `font: -apple-system-body` to the user's body size
// (17px at the default "Large"), so scale = measured body px / 17. Desktop and Mac never get the
// `dynamic-type` class and keep a 16px root, so they are unchanged.
//
// Fixed-height chrome (nav bar, record pill) keeps px heights and caps its label size
// (see globals.css, `.dt-fixed`).

export const DYNAMIC_TYPE_DEFAULT_BODY_PX = 17
export const DYNAMIC_TYPE_MIN_SCALE = 0.9
// Accessibility XXXL is a 53px body = 3.1x. Layout is px-based in places, so the UI follows up
// to 2x; past that text stops growing rather than breaking the layout.
export const DYNAMIC_TYPE_MAX_SCALE = 2

export function dynamicTypeScale(bodyPx: number): number {
  if (!Number.isFinite(bodyPx) || bodyPx <= 0) return 1
  const raw = bodyPx / DYNAMIC_TYPE_DEFAULT_BODY_PX
  return Math.min(DYNAMIC_TYPE_MAX_SCALE, Math.max(DYNAMIC_TYPE_MIN_SCALE, raw))
}

// Runs before first paint (layout.tsx) and again on resume. Self-contained: it is injected as text.
export const DYNAMIC_TYPE_BOOT_SCRIPT = `(function(){try{var ua=navigator.userAgent||'';var touchMac=/Macintosh/.test(ua)&&navigator.maxTouchPoints>1;if(!(/iPhone|iPad|iPod/.test(ua)||touchMac))return;var d=document,h=d.documentElement;function apply(){var p=d.createElement('span');p.style.cssText='position:absolute;visibility:hidden;font:-apple-system-body';p.textContent='x';h.appendChild(p);var px=parseFloat(getComputedStyle(p).fontSize);h.removeChild(p);var s=px>0?Math.min(${DYNAMIC_TYPE_MAX_SCALE},Math.max(${DYNAMIC_TYPE_MIN_SCALE},px/${DYNAMIC_TYPE_DEFAULT_BODY_PX})):1;h.classList.add('dynamic-type');h.style.setProperty('--dt-scale',String(s));}apply();addEventListener('visibilitychange',apply);addEventListener('focus',apply);addEventListener('pageshow',apply);}catch(e){}})();`
