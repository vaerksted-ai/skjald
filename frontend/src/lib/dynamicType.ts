// Dynamic Type for the webview UI.
//
// Every font size is in rem (Tailwind `text-[0.875rem]`, the named sizes in tailwind.config.js),
// so one number scales all text: the root font-size. On iPhone and iPad that number follows the
// iOS text-size setting. WebKit resolves `font: -apple-system-body` to the user's body size
// (17px at the default "Large"), so scale = measured body px / 17. Desktop and Mac never get the
// `dynamic-type` class and keep a 16px root, so they are unchanged.
//
// Only text scales: Tailwind spacing and sizes are px (tailwind.config.js `pxSpacing`), so padding,
// gaps and icon boxes keep their size. Controls that hold text use min-height + padding, not a
// fixed height, and chrome that cannot grow (tab labels, nav, initials in a circle) caps its font at
// `text-[length:min(Xrem,Ypx)]`. From DYNAMIC_TYPE_LARGE_SCALE the `dt-large` class is also set, which
// lets one-line truncated titles use up to three lines (globals.css `.dt-wrap`).

export const DYNAMIC_TYPE_DEFAULT_BODY_PX = 17
export const DYNAMIC_TYPE_MIN_SCALE = 0.9
// iOS accessibility sizes end at AX5, a 53px body = 3.1x. 3.2 leaves a little headroom. Checked at
// 1, 1.5, 2 and 3.1 on Home, a session (all three tabs) and Settings in a 390pt viewport.
export const DYNAMIC_TYPE_MAX_SCALE = 3.2
export const DYNAMIC_TYPE_LARGE_SCALE = 1.3

export function dynamicTypeScale(bodyPx: number): number {
  if (!Number.isFinite(bodyPx) || bodyPx <= 0) return 1
  const raw = bodyPx / DYNAMIC_TYPE_DEFAULT_BODY_PX
  return Math.min(DYNAMIC_TYPE_MAX_SCALE, Math.max(DYNAMIC_TYPE_MIN_SCALE, raw))
}

// Runs before first paint (layout.tsx) and again when the page may have changed size or come back
// from Settings. Self-contained: it is injected as text. The probe is measured at a 16px root with
// text-size-adjust off, so it is not itself scaled. It re-runs on visibilitychange, focus, pageshow,
// resize and visualViewport resize, and ignores a non-finite or non-positive reading (keeps the last scale).
export const DYNAMIC_TYPE_BOOT_SCRIPT = `(function(){try{var ua=navigator.userAgent||'';var touchMac=/Macintosh/.test(ua)&&navigator.maxTouchPoints>1;if(!(/iPhone|iPad|iPod/.test(ua)||touchMac))return;var d=document,h=d.documentElement;function apply(){try{var p=d.createElement('span');p.style.cssText='position:absolute;visibility:hidden;white-space:nowrap;-webkit-text-size-adjust:none;font:-apple-system-body';p.textContent='x';h.appendChild(p);var px=parseFloat(getComputedStyle(p).fontSize);h.removeChild(p);if(!isFinite(px)||px<=0)return;var s=Math.min(${DYNAMIC_TYPE_MAX_SCALE},Math.max(${DYNAMIC_TYPE_MIN_SCALE},px/${DYNAMIC_TYPE_DEFAULT_BODY_PX}));h.classList.add('dynamic-type');h.classList.toggle('dt-large',s>=${DYNAMIC_TYPE_LARGE_SCALE});h.style.setProperty('--dt-scale',String(s));}catch(e){}}apply();addEventListener('visibilitychange',apply);addEventListener('focus',apply);addEventListener('pageshow',apply);addEventListener('resize',apply);if(window.visualViewport)visualViewport.addEventListener('resize',apply);}catch(e){}})();`
